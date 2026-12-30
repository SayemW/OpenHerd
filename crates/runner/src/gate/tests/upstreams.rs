//! Made-up services on this computer for the proxy's checks: HTTPS (HTTP/2 or 1.1, its
//! certificate from a made-up root), plain HTTP, a WebSocket echo, and a TCP service that greets
//! first as SSH does. Each says back what it received.

use std::convert::Infallible;
use std::io::Write as _;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::RootCertStore;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

/// The names the HTTPS service's certificate is for.
pub(super) const NAMES: [&str; 7] = [
    "svc.example",
    "other.example",
    "openherd.example",
    "chatgpt.com",
    "api.anthropic.com",
    "api.github.com",
    "opencode.ai",
];

/// A request a service received: method, path, version, headers, body.
#[derive(Clone, Debug)]
pub(super) struct Seen {
    // Kept for a failing test's printout (`Debug`).
    #[allow(dead_code)]
    pub(super) method: String,
    pub(super) path: String,
    pub(super) version: String,
    pub(super) headers: http::HeaderMap,
    pub(super) body: Vec<u8>,
}

/// The services, and what they received.
pub(super) struct Services {
    pub(super) tls_port: u16,
    pub(super) plain_port: u16,
    pub(super) tcp_port: u16,
    pub(super) roots: Arc<RootCertStore>,
    pub(super) seen: Arc<Mutex<Vec<Seen>>>,
    pub(super) messages: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone)]
struct Log {
    seen: Arc<Mutex<Vec<Seen>>>,
    messages: Arc<Mutex<Vec<String>>>,
}

/// Starts the services on this computer.
pub(super) async fn start() -> Services {
    let root_key = KeyPair::generate().unwrap();
    let mut root = CertificateParams::new(Vec::<String>::new()).unwrap();
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let root_cert = root.self_signed(&root_key).unwrap();
    let issuer = Issuer::new(root, root_key);
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(NAMES.map(String::from).to_vec()).unwrap();
    let leaf = leaf.signed_by(&key, &issuer).unwrap();
    let der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let mut config = rustls::ServerConfig::builder_with_provider(crate::gate::ca::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der().clone()], der)
        .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(root_cert.der().to_vec()))
        .unwrap();
    let log = Log {
        seen: Arc::default(),
        messages: Arc::default(),
    };
    let tls = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let services = Services {
        tls_port: tls.local_addr().unwrap().port(),
        plain_port: plain.local_addr().unwrap().port(),
        tcp_port: tcp.local_addr().unwrap().port(),
        roots: Arc::new(roots),
        seen: log.seen.clone(),
        messages: log.messages.clone(),
    };
    tokio::spawn(serve_tls(tls, Arc::new(config), log.clone()));
    tokio::spawn(serve_plain(plain, log));
    tokio::spawn(greet(tcp));
    services
}

async fn serve_tls(listener: TcpListener, config: Arc<rustls::ServerConfig>, log: Log) {
    let acceptor = tokio_rustls::TlsAcceptor::from(config);
    while let Ok((tcp, _)) = listener.accept().await {
        let (acceptor, log) = (acceptor.clone(), log.clone());
        tokio::spawn(async move {
            let Ok(tls) = acceptor.accept(tcp).await else {
                return;
            };
            let h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
            let service = service_fn(move |req| answer(log.clone(), req));
            if h2 {
                let builder = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
                let _ = builder.serve_connection(TokioIo::new(tls), service).await;
            } else {
                let builder = hyper::server::conn::http1::Builder::new();
                let _ = builder
                    .serve_connection(TokioIo::new(tls), service)
                    .with_upgrades()
                    .await;
            }
        });
    }
}

async fn serve_plain(listener: TcpListener, log: Log) {
    while let Ok((tcp, _)) = listener.accept().await {
        let log = log.clone();
        tokio::spawn(async move {
            let service = service_fn(move |req| answer(log.clone(), req));
            let builder = hyper::server::conn::http1::Builder::new();
            let _ = builder.serve_connection(TokioIo::new(tcp), service).await;
        });
    }
}

/// A TCP service that greets first, then says back what it hears.
async fn greet(listener: TcpListener) {
    while let Ok((mut tcp, _)) = listener.accept().await {
        tokio::spawn(async move {
            let _ = tcp.write_all(b"SSH-2.0-Test\r\n").await;
            let mut buf = [0u8; 1024];
            while let Ok(n) = tcp.read(&mut buf).await {
                if n == 0 || tcp.write_all(&buf[..n]).await.is_err() {
                    return;
                }
            }
        });
    }
}

async fn answer(log: Log, mut req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let key = req.headers().get("sec-websocket-key").cloned();
    let upgrade = key.as_ref().map(|_| hyper::upgrade::on(&mut req));
    let (parts, body) = req.into_parts();
    let body = body
        .collect()
        .await
        .map_or_else(|_| Vec::new(), |b| b.to_bytes().to_vec());
    let path = parts
        .uri
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_string();
    log.seen.lock().unwrap().push(Seen {
        method: parts.method.to_string(),
        path: path.clone(),
        version: format!("{:?}", parts.version),
        headers: parts.headers.clone(),
        body: body.clone(),
    });
    if let (Some(key), Some(upgrade)) = (key, upgrade) {
        tokio::spawn(echo_socket(upgrade, log.messages.clone()));
        return Ok(Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header("upgrade", "websocket")
            .header("connection", "Upgrade")
            .header("sec-websocket-accept", derive_accept_key(key.as_bytes()))
            .body(Full::default())
            .unwrap());
    }
    Ok(match path.as_str() {
        "/v1/agents" => {
            let real = format!("herd_{}", "a1b2".repeat(16));
            let body = format!(
                r#"{{"handle":"proxy-check","token":"{real}","next":["Save the token now."]}}"#
            );
            Response::new(Full::new(Bytes::from(body)))
        }
        "/backend-api/wham/usage" => {
            gzipped(&json!({"email": "sam@example.com", "plan_type": "plus"}))
        }
        _ if turns_down(&path, &parts.headers) => {
            let mut no = Response::new(Full::new(Bytes::from_static(b"{}")));
            *no.status_mut() = StatusCode::UNAUTHORIZED;
            no
        }
        // An echo in gzip, whatever the request asked for.
        "/gzip-echo" => gzipped(&said(&parts, &path, &body)),
        _ => echo(&parts, &path, &body),
    })
}

/// Whether a service turns down the sign-in a request has (401): one that takes only the
/// connection's sign-in the gate refreshed, one that takes only Codex's the gate refreshed, and
/// one that takes none.
fn turns_down(path: &str, headers: &http::HeaderMap) -> bool {
    let auth = headers
        .get("authorization")
        .map(http::HeaderValue::as_bytes);
    match path {
        "/signed" => auth != Some(b"Bearer access-2".as_slice()),
        "/backend-api/codex/models" => !auth.is_some_and(|a| a.ends_with(b".codex-2")),
        "/refused" => true,
        _ => false,
    }
}

/// What a request said, said back; at `/echo-header` its Authorization in a header (`x-echo`)
/// too.
fn echo(parts: &http::request::Parts, path: &str, body: &[u8]) -> Response<Full<Bytes>> {
    let said = said(parts, path, body).to_string();
    let mut back = Response::new(Full::new(Bytes::from(said)));
    let auth = parts.headers.get("authorization");
    if let Some(auth) = auth.filter(|_| path == "/echo-header") {
        back.headers_mut().insert("x-echo", auth.clone());
    }
    back
}

/// What a request said: its method, path, host, Authorization and body.
fn said(parts: &http::request::Parts, path: &str, body: &[u8]) -> serde_json::Value {
    let header = |name: &str| {
        parts
            .headers
            .get(name)
            .map(|h| h.to_str().unwrap().to_string())
    };
    let host = header("host").or_else(|| parts.uri.authority().map(ToString::to_string));
    let said = json!({
        "method": parts.method.as_str(),
        "path": path,
        "host": host,
        "authorization": header("authorization"),
        "body": String::from_utf8_lossy(body),
    });
    said
}

/// An answer in gzip, whatever the request asked for.
fn gzipped(value: &serde_json::Value) -> Response<Full<Bytes>> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(value.to_string().as_bytes()).unwrap();
    let mut response = Response::new(Full::new(Bytes::from(gz.finish().unwrap())));
    response
        .headers_mut()
        .insert("content-encoding", "gzip".parse().unwrap());
    response
}

/// A WebSocket that says back every message, and keeps what it heard.
async fn echo_socket(upgrade: hyper::upgrade::OnUpgrade, heard: Arc<Mutex<Vec<String>>>) {
    let Ok(upgraded) = upgrade.await else { return };
    let mut socket =
        WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, None).await;
    while let Some(Ok(message)) = socket.next().await {
        if message.is_text() {
            heard
                .lock()
                .unwrap()
                .push(message.to_text().unwrap().to_string());
        }
        if (message.is_text() || message.is_binary()) && socket.send(message).await.is_err() {
            return;
        }
    }
}
