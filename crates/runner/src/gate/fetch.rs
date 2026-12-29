//! The gate's own requests: sign-ins refreshed (Google, Grok Build, GitHub, `ChatGPT`) and GitHub
//! asked about forks. Over HTTPS only, to an address the gate checked, as the box's requests are.

use std::sync::Arc;
use std::time::Duration;

use http::{Request, header};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use tokio::runtime::Handle;

use super::net::Net;
use super::proxy::body;
use super::state::Outside;
use super::tls::{Alpn, Tls};

/// Characters a form's value keeps as they are.
const FORM: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// The most the gate reads of an answer to its own request.
const ANSWER_LIMIT: usize = 1 << 20;

/// Requests made from the gate's runtime, waited for on a blocking thread.
pub(crate) struct Fetch {
    net: Arc<Net>,
    tls: Arc<Tls>,
    runtime: Handle,
}

impl Fetch {
    /// Requests over `net` and `tls`, run on `runtime`.
    pub(crate) fn new(net: Arc<Net>, tls: Arc<Tls>, runtime: Handle) -> Self {
        Self { net, tls, runtime }
    }

    async fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Result<Value, String> {
        let uri: http::Uri = url.parse().map_err(|_| format!("{url} isn't a URL"))?;
        if uri.scheme_str() != Some("https") {
            return Err(format!("{url}: the gate sends keys over HTTPS only"));
        }
        let host = uri.host().ok_or("no host")?.to_string();
        let port = uri.port_u16().unwrap_or(443);
        let tcp = self
            .net
            .connect(&host, port)
            .await
            .map_err(|e| e.to_string())?;
        let tls = self.tls.connect(Alpn::H1, &host, tcp).await?;
        let (mut send, conn) = http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|e| e.to_string())?;
        tokio::spawn(conn);
        let authority = uri
            .authority()
            .map_or(host.clone(), |a| a.as_str().to_string());
        let path = uri.path_and_query().map_or("/", |p| p.as_str());
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, authority);
        if !headers
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("user-agent"))
        {
            req = req.header(header::USER_AGENT, "openherd-gate");
        }
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let req = req.body(body::full(body)).map_err(|e| e.to_string())?;
        let response = send.send_request(req).await.map_err(|e| e.to_string())?;
        let status = response.status();
        let answer = body::read(response.into_body(), ANSWER_LIMIT).await?;
        if !status.is_success() {
            return Err(format!("{url} answered {status}"));
        }
        serde_json::from_slice(&answer).map_err(|e| e.to_string())
    }

    fn wait(
        &self,
        limit: Duration,
        call: impl Future<Output = Result<Value, String>>,
    ) -> Result<Value, String> {
        self.runtime
            .block_on(tokio::time::timeout(limit, call))
            .unwrap_or_else(|_| Err("no answer in time".to_string()))
    }
}

impl Outside for Fetch {
    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
        let form: Vec<String> = fields
            .iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    utf8_percent_encode(k, FORM),
                    utf8_percent_encode(v, FORM)
                )
            })
            .collect();
        let headers = [
            ("Accept", "application/json"),
            ("Content-Type", "application/x-www-form-urlencoded"),
        ];
        let call = self.call("POST", url, &headers, form.join("&").into_bytes());
        self.wait(Duration::from_secs(20), call)
    }

    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &Value,
    ) -> Result<Value, String> {
        let json = [
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
        ];
        let headers = [&json, headers].concat();
        let call = self.call("POST", url, &headers, body.to_string().into_bytes());
        self.wait(Duration::from_secs(20), call)
    }

    fn get_json(&self, url: &str, headers: &[(&str, &str)]) -> Result<Value, String> {
        self.wait(
            Duration::from_secs(10),
            self.call("GET", url, headers, Vec::new()),
        )
    }
}
