//! CONNECT tunnels. A tunnel opens to any host on the internet; inside it, the gate speaks TLS to
//! the box itself (a certificate for the tunnel's host, signed by its CA) and checks every request
//! again. What isn't HTTP goes through as TCP, to an address the gate checked, and so does TLS the
//! gate doesn't open (`unopened`).

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use http::{Request, Response, StatusCode, header};
use hyper::body::Incoming;
use hyper::server::conn::{http1, http2};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustls::server::Acceptor;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite};
use tokio::time::timeout;
use tokio_rustls::LazyConfigAcceptor;
use tokio_rustls::server::TlsStream;

use super::body::{self, Body};
use super::rewind::Rewind;
use super::{Ctx, Scope, Target, forward, plain, unopened};
use crate::gate::json::Json;
use crate::gate::net::{LOCAL, bare};
use crate::gate::rules::named;
use crate::gate::state::Line;
use crate::gate::tls::Alpn;

/// What the box sends first in a tunnel.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    /// A TLS handshake.
    Tls,
    /// An HTTP/1 request.
    H1,
    /// HTTP/2, with no TLS.
    H2,
    /// Anything else: TCP.
    Raw,
    /// Nothing more: the box closed it, or didn't say what it is in time.
    Closed,
}

const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// How long the box has to say what a tunnel is, and to finish the gate's TLS handshake. Then the
/// gate closes the tunnel, as HTTP/1 does a request that doesn't come.
pub(super) const WAIT: Duration = Duration::from_secs(30);

/// What a tunnel's first bytes are; None until there are enough to tell.
fn classify(first: &[u8]) -> Option<Kind> {
    let byte = *first.first()?;
    if byte == 0x16 {
        return Some(Kind::Tls);
    }
    if first.starts_with(H2_PREFACE) {
        return Some(Kind::H2);
    }
    if H2_PREFACE.starts_with(first) {
        return None;
    }
    // An HTTP/1 request starts with its method (a token) and a space.
    let token = first.iter().take_while(|b| tchar(**b)).count();
    match first.get(token) {
        Some(b' ') if token > 0 => Some(Kind::H1),
        Some(_) => Some(Kind::Raw),
        None if token >= 32 => Some(Kind::Raw),
        None => None,
    }
}

/// Whether a byte may be in an HTTP token.
fn tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Reads a tunnel's first bytes, until they say what it is ([`WAIT`] at most).
async fn sniff<IO: AsyncRead + Unpin>(io: &mut IO) -> (Kind, Vec<u8>) {
    let mut first = Vec::new();
    let kind = timeout(WAIT, read_first(io, &mut first)).await;
    (kind.unwrap_or(Kind::Closed), first)
}

/// Reads into `first` until it says what the tunnel is.
async fn read_first<IO: AsyncRead + Unpin>(io: &mut IO, first: &mut Vec<u8>) -> Kind {
    loop {
        if let Some(kind) = classify(first) {
            return kind;
        }
        let mut chunk = [0u8; 2048];
        match io.read(&mut chunk).await {
            Ok(0) | Err(_) if first.is_empty() => return Kind::Closed,
            Ok(0) | Err(_) => return Kind::Raw,
            Ok(n) => first.extend_from_slice(&chunk[..n]),
        }
    }
}

/// A CONNECT: refused for this computer and its network; otherwise opened, and read.
pub(crate) async fn connect(ctx: Arc<Ctx>, req: Request<Incoming>) -> Response<Body> {
    let Some(authority) = req.uri().authority().cloned() else {
        return plain(StatusCode::BAD_REQUEST, "CONNECT needs a host and port");
    };
    let Some(port) = authority.port_u16() else {
        return plain(StatusCode::BAD_REQUEST, "CONNECT needs a host and port");
    };
    let host = bare(authority.host());
    let gate = ctx.gate.clone();
    let name = host.clone();
    let local = tokio::task::spawn_blocking(move || gate.net.local(&name))
        .await
        .unwrap_or(true);
    if local {
        let said = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok());
        ctx.gate.log.request(&Line {
            ok: false,
            method: "CONNECT",
            host: &said.map_or_else(|| host.clone(), named),
            path: "",
            why: LOCAL,
        });
        return plain(StatusCode::FORBIDDEN, LOCAL);
    }
    let target = Target {
        host,
        port,
        tls: false,
    };
    tokio::spawn(async move {
        if let Ok(upgraded) = hyper::upgrade::on(req).await {
            inside(ctx, target, TokioIo::new(upgraded)).await;
        }
    });
    Response::new(body::empty())
}

/// What the box sends in a tunnel: TLS (with the gate, or passed on unopened), HTTP, or TCP.
async fn inside<IO>(ctx: Arc<Ctx>, target: Target, mut io: IO)
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (kind, first) = sniff(&mut io).await;
    let io = Rewind::new(first, io);
    match kind {
        Kind::Tls if unopened::passes(&ctx, &target.host).await => {
            unopened::pass(ctx, target, io).await;
        }
        Kind::Tls => tls(ctx, target, io).await,
        Kind::H1 => serve(ctx, target, io, false).await,
        Kind::H2 => serve(ctx, target, io, true).await,
        Kind::Raw => relay(ctx, target, io, NOT_HTTP).await,
        Kind::Closed => {}
    }
}

/// The gate's TLS to the box, for the tunnel's host: the name the box gives in its TLS must be
/// that host (the gate never connects anywhere else for it). The box has [`WAIT`] to finish the
/// handshake.
async fn tls<IO>(ctx: Arc<Ctx>, target: Target, io: IO)
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Ok(Some(mut stream)) = timeout(WAIT, handshake(&ctx, &target, io)).await else {
        return;
    };
    let target = Target {
        tls: true,
        ..target
    };
    if stream.get_ref().1.alpn_protocol() == Some(b"h2") {
        return serve(ctx, target, stream, true).await;
    }
    let (kind, first) = sniff(&mut stream).await;
    let io = Rewind::new(first, stream);
    match kind {
        Kind::H1 => serve(ctx, target, io, false).await,
        Kind::H2 => serve(ctx, target, io, true).await,
        Kind::Raw | Kind::Tls => relay(ctx, target, io, NOT_HTTP).await,
        Kind::Closed => {}
    }
}

/// The gate's side of the box's TLS handshake, with a certificate for the tunnel's host; None if
/// it fails, or names another host.
async fn handshake<IO>(ctx: &Ctx, target: &Target, io: IO) -> Option<TlsStream<IO>>
where
    IO: AsyncRead + AsyncWrite + Unpin,
{
    let start = LazyConfigAcceptor::new(Acceptor::default(), io)
        .await
        .ok()?;
    let hello = start.client_hello();
    if misnamed(ctx, target, hello.server_name().map(bare).as_deref()) {
        return None;
    }
    let offered: Vec<Vec<u8>> = hello
        .alpn()
        .map_or_else(Vec::new, |a| a.map(<[u8]>::to_vec).collect());
    let http = offered.iter().any(|p| p == b"h2" || p == b"http/1.1");
    let alpn = if http {
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    } else {
        Vec::new()
    };
    let config = ctx.ca.server_config(&target.host, alpn).ok()?;
    start.into_stream(config).await.ok()
}

/// Whether the box's TLS names another host than its tunnel's; logged.
pub(super) fn misnamed(ctx: &Ctx, target: &Target, name: Option<&str>) -> bool {
    let Some(name) = name.filter(|n| *n != target.host) else {
        return false;
    };
    let why = format!(
        "the TLS name ({name}) doesn't match where the tunnel goes ({})",
        target.host
    );
    log_tunnel(ctx, target, false, &why);
    true
}

/// HTTP inside a tunnel: every request to the tunnel's target, checked.
async fn serve<IO>(ctx: Arc<Ctx>, target: Target, io: IO, h2: bool)
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let scope = Arc::new(Scope::tunnel(target));
    let service = service_fn(move |req: Request<Incoming>| {
        let (ctx, scope) = (ctx.clone(), scope.clone());
        async move { Ok::<_, Infallible>(forward::handle(ctx, scope, req).await) }
    });
    let io = TokioIo::new(io);
    if h2 {
        let _ = http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            .max_concurrent_streams(200)
            .serve_connection(io, service)
            .await;
    } else {
        let _ = http1::Builder::new()
            .timer(TokioTimer::new())
            .preserve_header_case(true)
            .serve_connection(io, service)
            .with_upgrades()
            .await;
    }
}

/// What the log says of TCP that isn't HTTP.
const NOT_HTTP: &str = "TCP, not HTTP: the gate adds nothing to it";

/// TCP passed through to the tunnel's target, at an address the gate checked (over the gate's TLS,
/// the service's own, if the gate opened the box's). Nothing of the person's goes with it. `why`:
/// what the log says of it.
pub(super) async fn relay<IO>(ctx: Arc<Ctx>, target: Target, mut io: IO, why: &str)
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let tcp = match ctx.gate.net.connect(&target.host, target.port).await {
        Ok(tcp) => tcp,
        Err(refusal) => return log_tunnel(&ctx, &target, false, &refusal.to_string()),
    };
    log_tunnel(&ctx, &target, true, why);
    if target.tls {
        if let Ok(mut up) = ctx.tls.connect(Alpn::None, &target.host, tcp).await {
            let _ = tokio::io::copy_bidirectional(&mut io, &mut up).await;
        }
    } else {
        let mut up = tcp;
        let _ = tokio::io::copy_bidirectional(&mut io, &mut up).await;
    }
}

/// A tunnel's line in the log.
fn log_tunnel(ctx: &Ctx, target: &Target, ok: bool, why: &str) {
    ctx.gate.log.write(vec![
        ("ok", Json::Bool(ok)),
        ("method", Json::str("CONNECT")),
        ("host", Json::Str(target.host.clone())),
        ("path", Json::Str(format!(":{}", target.port))),
        ("why", Json::str(why)),
    ]);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::AsyncWriteExt as _;
    use tokio::time::{Instant, timeout};

    use super::*;
    use crate::gate::ca::{Ca, provider};
    use crate::gate::tests::Fixture;
    use crate::gate::tls::Tls;

    /// Longer than the gate waits.
    const PATIENCE: Duration = Duration::from_secs(60);

    #[tokio::test(start_paused = true)]
    async fn a_tunnel_that_says_too_little_is_closed_in_time() {
        for sent in [&b""[..], b"GE"] {
            let (mut the_box, mut gate) = tokio::io::duplex(1 << 16);
            the_box.write_all(sent).await.unwrap();
            let started = Instant::now();
            let read = timeout(PATIENCE, sniff(&mut gate)).await;
            assert!(
                read.is_ok(),
                "the gate stops waiting for more than {sent:?}"
            );
            assert!(started.elapsed() >= Duration::from_secs(30), "{sent:?}");
            drop(the_box);
        }
    }

    /// What a TLS client sends first, naming `host`.
    fn client_hello(host: &str) -> Vec<u8> {
        let config = rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(host.to_string()).unwrap();
        let mut client = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
        let mut hello = Vec::new();
        client.write_tls(&mut hello).unwrap();
        hello
    }

    #[tokio::test(start_paused = true)]
    async fn a_tls_handshake_that_stalls_is_given_up_in_time() {
        let fx = Fixture::new();
        let ctx = Arc::new(Ctx {
            gate: fx.gate.clone(),
            ca: Ca::load_or_make(&fx.dir.join("ca")).unwrap(),
            tls: Arc::new(Tls::new(&Tls::web_roots()).unwrap()),
        });
        // A TLS record's first byte and nothing more; a whole hello, never followed up.
        let whole = client_hello("svc.example");
        for (host, sent) in [
            ("svc.example", vec![0x16]),
            ("svc.example", whole),
            ("opencode.ai", vec![0x16]),
        ] {
            let target = Target {
                host: host.into(),
                port: 443,
                tls: false,
            };
            let (mut the_box, gate) = tokio::io::duplex(1 << 16);
            the_box.write_all(&sent).await.unwrap();
            let started = Instant::now();
            let done = timeout(PATIENCE, inside(ctx.clone(), target, gate)).await;
            assert!(
                done.is_ok(),
                "the gate gives up a handshake of {} bytes",
                sent.len()
            );
            assert!(started.elapsed() >= Duration::from_secs(30));
            drop(the_box);
        }
    }

    #[test]
    fn a_tunnels_first_bytes_say_what_it_is() {
        assert_eq!(classify(&[0x16, 3, 1]), Some(Kind::Tls));
        assert_eq!(classify(b"GET / HTTP/1.1\r\n"), Some(Kind::H1));
        assert_eq!(classify(b"GE"), None);
        assert_eq!(classify(b"SSH-2.0-OpenSSH_9.6\r\n"), Some(Kind::Raw));
        assert_eq!(classify(b"\x00\x01CANARY"), Some(Kind::Raw));
        assert_eq!(classify(b"PRI * HTTP/2.0\r\n"), None);
        assert_eq!(classify(H2_PREFACE), Some(Kind::H2));
        assert_eq!(classify(b"PRI * HTTP/1.1\r\n"), Some(Kind::H1));
        assert_eq!(classify(&[b'A'; 40]), Some(Kind::Raw));
        assert_eq!(classify(b""), None);
    }
}
