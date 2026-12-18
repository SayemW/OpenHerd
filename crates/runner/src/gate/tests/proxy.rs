//! The proxy on this computer, with a client that trusts the gate's certificate going through it
//! to made-up services, as the box does.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{Request, StatusCode};
use http_body_util::{BodyExt as _, Full};
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::client::TlsStream;

use super::upstreams::{self, NAMES, Services};
use super::{Fixture, j};
use crate::gate::ca::Ca;
use crate::gate::proxy::{self, Ctx};
use crate::gate::tls::Tls;

/// The gate's proxy, the made-up services, and the gate's certificate the client trusts.
pub(super) struct Rig {
    pub(super) fx: Fixture,
    pub(super) proxy: SocketAddr,
    pub(super) up: Services,
    ca: CertificateDer<'static>,
}

impl Rig {
    /// The proxy; `loopback`: whether it may reach this computer (the services are here).
    pub(super) async fn new(loopback: bool) -> Self {
        let fx = Fixture::with(|net| net.let_loopback = loopback);
        for name in NAMES.into_iter().chain(["nocert.example"]) {
            fx.names.set(name, &["127.0.0.1"]);
        }
        let up = upstreams::start().await;
        let ca = Ca::load_or_make(&fx.dir.join("ca")).unwrap();
        let cert = ca.cert().clone();
        let tls = Arc::new(Tls::new(&up.roots).unwrap());
        let ctx = Ctx {
            gate: fx.gate.clone(),
            ca,
            tls,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = listener.local_addr().unwrap();
        tokio::spawn(proxy::serve(Arc::new(ctx), listener));
        Self {
            fx,
            proxy,
            up,
            ca: cert,
        }
    }

    /// A tunnel: the connection after the gate's `200`, or what the gate answered instead.
    pub(super) async fn connect(&self, host: &str, port: u16) -> Result<TcpStream, String> {
        let mut tcp = TcpStream::connect(self.proxy).await.unwrap();
        let ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
        tcp.write_all(ask.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0u8; 1];
            if tcp.read(&mut byte).await.unwrap_or(0) == 0 {
                break;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        if head.lines().next().is_some_and(|l| l.contains(" 200")) {
            return Ok(tcp);
        }
        // The gate keeps the connection open after its answer: closing this side closes it too.
        tcp.shutdown().await.unwrap();
        Err(head + &read_all(&mut tcp).await)
    }

    /// The gate's TLS, as the box speaks it: trusting the gate's certificate, naming `sni`.
    pub(super) async fn tls(
        &self,
        tcp: TcpStream,
        sni: &str,
        alpn: &[&[u8]],
    ) -> std::io::Result<TlsStream<TcpStream>> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(self.ca.clone()).unwrap();
        let mut config = rustls::ClientConfig::builder_with_provider(crate::gate::ca::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = alpn.iter().map(|a| a.to_vec()).collect();
        let name = ServerName::try_from(sni.to_string()).unwrap();
        tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
    }

    /// HTTPS to a made-up service through a tunnel, over HTTP/1.1.
    pub(super) async fn https(
        &self,
        host: &str,
        req: Request<Full<Bytes>>,
    ) -> (StatusCode, Vec<u8>) {
        let tcp = self.connect(host, self.up.tls_port).await.unwrap();
        let tls = self.tls(tcp, host, &[b"http/1.1"]).await.unwrap();
        send(h1(tls).await, req).await
    }

    /// The gate's log.
    pub(super) fn log(&self) -> String {
        std::fs::read_to_string(self.fx.dir.join("log").join("requests.jsonl")).unwrap_or_default()
    }

    /// A Codex sign-in, made up, naming the account ids `acct-real` and `user-real`.
    pub(super) fn codex(&self) {
        let claims = json!({"https://api.openai.com/auth": {"chatgpt_account_id": "acct-real", "chatgpt_user_id": "user-real"}});
        let payload = base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            claims.to_string(),
        );
        let login = json!({"tokens": {"access_token": format!("x.{payload}.y"), "account_id": "acct-real"}});
        std::fs::write(
            self.fx.gate.secrets.join("codex_auth.json"),
            login.to_string(),
        )
        .unwrap();
    }
}

/// HTTP/1.1 over `io`.
pub(super) async fn h1<IO>(io: IO) -> http1::SendRequest<Full<Bytes>>
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (send, conn) = http1::handshake(TokioIo::new(io)).await.unwrap();
    tokio::spawn(conn);
    send
}

/// A request, and its answer read whole.
pub(super) async fn send(
    mut sender: http1::SendRequest<Full<Bytes>>,
    req: Request<Full<Bytes>>,
) -> (StatusCode, Vec<u8>) {
    let response = sender.send_request(req).await.unwrap();
    let status = response.status();
    (
        status,
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
}

/// A request to `url` (`Host`: its authority).
pub(super) fn get(method: &str, url: &str, body: &[u8]) -> Request<Full<Bytes>> {
    let uri: http::Uri = url.parse().unwrap();
    Request::builder()
        .method(method)
        .uri(uri.path_and_query().unwrap().as_str())
        .header("host", uri.authority().unwrap().as_str())
        .body(Full::new(Bytes::copy_from_slice(body)))
        .unwrap()
}

/// Writes `bytes`, then reads what comes back until the connection closes.
pub(super) async fn raw<IO: AsyncRead + AsyncWrite + Unpin>(io: &mut IO, bytes: &[u8]) -> String {
    io.write_all(bytes).await.unwrap();
    read_all(io).await
}

/// Writes `bytes` and closes this side (a service may answer until then), then reads to the end.
pub(super) async fn raw_then_close<IO>(io: &mut IO, bytes: &[u8]) -> String
where
    IO: AsyncRead + AsyncWrite + Unpin,
{
    io.write_all(bytes).await.unwrap();
    io.shutdown().await.unwrap();
    read_all(io).await
}

/// What comes back until the connection closes, which it must within ten seconds.
async fn read_all<IO: AsyncRead + Unpin>(io: &mut IO) -> String {
    let mut out = Vec::new();
    let read = async {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = io.read(&mut buf).await {
            out.extend_from_slice(&buf[..n]);
        }
    };
    let closed = tokio::time::timeout(Duration::from_secs(10), read).await;
    let got = String::from_utf8_lossy(&out).into_owned();
    assert!(closed.is_ok(), "the connection stayed open: {got}");
    got
}

fn said(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(body)))
}

#[tokio::test]
async fn https_through_a_tunnel_over_http1_and_http2() {
    let rig = Rig::new(true).await;
    let port = rig.up.tls_port;
    let (status, body) = rig
        .https(
            "svc.example",
            get("GET", &format!("https://svc.example:{port}/hello?x=1"), b""),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let echo = said(&body);
    assert_eq!(echo["path"], "/hello?x=1");
    assert_eq!(echo["host"], format!("svc.example:{port}"));
    let tcp = rig.connect("svc.example", port).await.unwrap();
    let tls = rig.tls(tcp, "svc.example", &[b"h2"]).await.unwrap();
    assert_eq!(
        tls.get_ref().1.alpn_protocol(),
        Some(&b"h2"[..]),
        "the box gets HTTP/2"
    );
    let (mut send, conn) = http2::handshake(TokioExecutor::new(), TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(conn);
    for path in ["/one", "/two"] {
        let req = Request::get(format!("https://svc.example:{port}{path}"))
            .body(Full::new(Bytes::new()))
            .unwrap();
        let response = send.send_request(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let echo = said(&response.into_body().collect().await.unwrap().to_bytes());
        assert_eq!(echo["path"], path);
    }
    let seen = rig.up.seen.lock().unwrap().clone();
    assert!(
        seen.iter().all(|s| s.version == "HTTP/2.0"),
        "the gate speaks HTTP/2 to a service that does"
    );
    let log = rig.log();
    assert_eq!(
        log.matches(r#""host": "svc.example", "path": "/hello", "why": "internet""#)
            .count(),
        1,
        "{log}"
    );
    assert!(log.contains(r#""path": "/two""#));
}

#[tokio::test]
async fn plain_http_through_the_proxy() {
    let rig = Rig::new(true).await;
    let port = rig.up.plain_port;
    let tcp = TcpStream::connect(rig.proxy).await.unwrap();
    let url = format!("http://svc.example:{port}/plain");
    let req = Request::get(&url)
        .header("host", format!("svc.example:{port}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let (status, body) = send(h1(tcp).await, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(said(&body)["path"], "/plain");
    let mut tcp = TcpStream::connect(rig.proxy).await.unwrap();
    let got = raw(
        &mut tcp,
        b"GET /x HTTP/1.1\r\nHost: svc.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        got.starts_with("HTTP/1.1 400"),
        "a proxy request names its URL: {got}"
    );
    let mut tcp = TcpStream::connect(rig.proxy).await.unwrap();
    let got = raw(
        &mut tcp,
        b"CONNECT svc.example HTTP/1.1\r\nHost: svc.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        got.starts_with("HTTP/1.1 400"),
        "CONNECT names a port: {got}"
    );
}

#[tokio::test]
async fn openherd_sign_up_and_its_placeholder_through_the_proxy() {
    let rig = Rig::new(true).await;
    let port = rig.up.tls_port;
    let base = format!("https://openherd.example:{port}");
    let (status, body) = rig
        .https(
            "openherd.example",
            get("POST", &format!("{base}/v1/agents"), b"{}"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let token = said(&body)["token"].as_str().unwrap().to_string();
    assert!(
        token.starts_with("herd_gate_") && !String::from_utf8_lossy(&body).contains("a1b2a1b2")
    );
    let mut wait = get("GET", &format!("{base}/v1/wait"), b"");
    wait.headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (status, body) = rig.https("openherd.example", wait).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        said(&body)["authorization"],
        format!("Bearer herd_{}", "a1b2".repeat(16))
    );
    assert!(
        !rig.log().contains("a1b2a1b2"),
        "the log never holds the key"
    );
}

#[tokio::test]
async fn encoded_bodies_are_read_both_ways() {
    let rig = Rig::new(true).await;
    let port = rig.up.tls_port;
    let messages = format!("https://api.anthropic.com:{port}/v1/messages");
    let mcp =
        j(&json!({"model": "m", "messages": [], "mcp_servers": [{"url": "https://mcp.example"}]}));
    let fine = j(&json!({"model": "m", "messages": []}));
    for (encoding, packed) in [
        ("gzip", gzip(&mcp)),
        ("zstd", zstd(&mcp)),
        ("compress", mcp.clone()),
    ] {
        let mut req = get("POST", &messages, &packed);
        req.headers_mut()
            .insert("content-encoding", encoding.parse().unwrap());
        let (status, _) = rig.https("api.anthropic.com", req).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "MCP servers in a {encoding} body"
        );
    }
    let mut req = get("POST", &messages, &gzip(&fine));
    req.headers_mut()
        .insert("content-encoding", "gzip".parse().unwrap());
    let (status, _) = rig.https("api.anthropic.com", req).await;
    assert_eq!(status, StatusCode::OK);
    let seen = rig.up.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "only the fine one reached the service");
    assert_eq!(seen[0].body, gzip(&fine), "as the box sent it");
    assert_eq!(seen[0].headers["content-encoding"], "gzip");
    let claude = ["sk", "ant", "test", "claude"].join("-");
    assert_eq!(seen[0].headers["authorization"], format!("Bearer {claude}"));
    rig.codex();
    let usage = format!("https://chatgpt.com:{port}/backend-api/wham/usage");
    let (status, body) = rig.https("chatgpt.com", get("GET", &usage, b"")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        said(&body),
        json!({"email": "agent@openherd.invalid", "plan_type": "plus"}),
        "decoded, and no email"
    );
    let asked = rig.up.seen.lock().unwrap().last().unwrap().headers.clone();
    assert_eq!(
        asked["accept-encoding"], "identity",
        "the gate asks for an answer it reads plain"
    );
}

#[tokio::test]
async fn a_service_whose_certificate_isnt_for_its_name_is_not_reached() {
    let rig = Rig::new(true).await;
    let url = format!("https://nocert.example:{}/", rig.up.tls_port);
    let (status, body) = rig.https("nocert.example", get("GET", &url, b"")).await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert!(rig.up.seen.lock().unwrap().is_empty());
}

fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(data).unwrap();
    gz.finish().unwrap()
}

fn zstd(data: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
}
