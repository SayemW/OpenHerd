//! `openherd connect`'s requests, from this computer: the MCP server's first request, and its
//! OAuth sign-in. Through one door, [`Web`], so a test can stand in for every service.

use std::time::Duration;

use serde_json::Value;

/// A request.
#[derive(Debug, Clone, Default)]
pub(super) struct Ask {
    /// GET or POST.
    pub(super) method: &'static str,
    /// Where it goes.
    pub(super) url: String,
    /// Its headers.
    pub(super) headers: Vec<(String, String)>,
    /// What it sends.
    pub(super) body: String,
    /// Whether its answer's body is read (an MCP server's may be a stream that stays open).
    pub(super) read: bool,
}

impl Ask {
    /// A GET of JSON.
    pub(super) fn get(url: &str) -> Self {
        Self {
            method: "GET",
            url: url.to_string(),
            headers: vec![("Accept".into(), "application/json".into())],
            read: true,
            ..Self::default()
        }
    }

    /// A POST of JSON.
    pub(super) fn json(url: &str, body: &Value) -> Self {
        Self {
            method: "POST",
            url: url.to_string(),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                ("Content-Type".into(), "application/json".into()),
            ],
            body: body.to_string(),
            read: true,
        }
    }

    /// A POST of a form.
    pub(super) fn form(url: &str, fields: &[(&str, &str)]) -> Self {
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        Self {
            method: "POST",
            url: url.to_string(),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
            ],
            body,
            read: true,
        }
    }

    /// With this header too.
    pub(super) fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

/// A form's or a query's value, encoded.
pub(super) fn encode(text: &str) -> String {
    const KEEP: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    percent_encoding::utf8_percent_encode(text, KEEP).to_string()
}

/// A service's answer: any status.
#[derive(Debug, Clone, Default)]
pub(super) struct Reply {
    /// Its status.
    pub(super) status: u16,
    /// Its headers, as (name, value).
    pub(super) headers: Vec<(String, String)>,
    /// Its body, if it was read.
    pub(super) body: String,
}

impl Reply {
    /// Whether it's a good answer (2xx).
    pub(super) fn good(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The header called `name` (in any case), if it has it.
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Its body as JSON, if it's a good answer and JSON.
    pub(super) fn json(&self) -> Option<Value> {
        self.good()
            .then(|| serde_json::from_str(&self.body).ok())
            .flatten()
    }
}

/// Where requests go: the internet, or a test's stand-in for it.
pub(super) trait Web {
    /// Sends a request: the answer, whatever its status, or why there's none.
    fn send(&self, ask: &Ask) -> Result<Reply, String>;
}

/// The internet.
pub(super) struct Internet;

impl Web for Internet {
    fn send(&self, ask: &Ask) -> Result<Reply, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent("openherd")
            .build()
            .into();
        let got = if ask.method == "POST" {
            let mut req = agent.post(&ask.url);
            for (k, v) in &ask.headers {
                req = req.header(k, v);
            }
            req.send(ask.body.as_str())
        } else {
            let mut req = agent.get(&ask.url);
            for (k, v) in &ask.headers {
                req = req.header(k, v);
            }
            req.call()
        };
        let mut response = got.map_err(|e| e.to_string())?;
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let body = if ask.read {
            response
                .body_mut()
                .with_config()
                .limit(1 << 20)
                .read_to_string()
                .map_err(|e| e.to_string())?
        } else {
            String::new()
        };
        Ok(Reply {
            status: response.status().as_u16(),
            headers,
            body,
        })
    }
}
