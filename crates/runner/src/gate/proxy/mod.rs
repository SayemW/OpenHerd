//! The proxy: the box's requests come in on the gate's port, as plain-HTTP proxy requests or
//! CONNECT tunnels. A tunnel's TLS is the gate's own (the box trusts its CA), so every request
//! inside is read and checked like any other. What isn't HTTP goes through as TCP, to an address
//! the gate checked, with nothing of the person's in it, and so does TLS the gate leaves unopened
//! (`unopened`).

pub(crate) mod body;
mod forward;
mod headers;
mod rewind;
mod scrub;
mod tunnel;
mod unopened;
mod upstream;
mod ws;

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use http::{HeaderValue, Method, Response, StatusCode, header};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};

use super::ca::Ca;
use super::rules::blocked_json;
use super::state::Gate;
use super::tls::Tls;
use body::Body;
use upstream::Pool;

/// What the proxy works with.
pub(crate) struct Ctx {
    /// The gate: its rules, keys and log.
    pub(crate) gate: Arc<Gate>,
    /// Its certificate authority.
    pub(crate) ca: Ca,
    /// Its TLS to services.
    pub(crate) tls: Arc<Tls>,
}

/// Where requests go: a host, a port, and whether over TLS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    /// The host, lowercased, without brackets or trailing dots.
    pub(crate) host: String,
    /// The port.
    pub(crate) port: u16,
    /// Whether the service is spoken to over TLS (and the box to over the gate's).
    pub(crate) tls: bool,
}

impl Target {
    /// `https` or `http`.
    pub(crate) fn scheme(&self) -> &'static str {
        if self.tls { "https" } else { "http" }
    }

    /// The host, and the port unless it's the scheme's own: as `Host` names it.
    pub(crate) fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let default = if self.tls { 443 } else { 80 };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// A connection from the box: the proxy's port (each request says where it goes), or a tunnel
/// (every request goes to its target, over connections kept for it).
pub(crate) struct Scope {
    tunnel: Option<(Target, Pool)>,
}

impl Scope {
    /// The proxy's own port.
    fn proxy() -> Self {
        Self { tunnel: None }
    }

    /// A tunnel to `target`.
    fn tunnel(target: Target) -> Self {
        Self {
            tunnel: Some((target.clone(), Pool::new(target))),
        }
    }
}

/// Serves the box until the gate stops. When it can't take a connection (out of files, say), its
/// output says why, and it waits longer each time, up to a second, until it can again.
pub(crate) async fn serve(ctx: Arc<Ctx>, listener: TcpListener) {
    let mut wait = Duration::ZERO;
    loop {
        match listener.accept().await {
            Ok((tcp, _)) => {
                if !wait.is_zero() {
                    eprintln!("the gate takes connections again");
                    wait = Duration::ZERO;
                }
                let _ = tcp.set_nodelay(true);
                tokio::spawn(outer(ctx.clone(), tcp));
            }
            Err(e) => {
                if wait.is_zero() {
                    eprintln!("the gate can't take a connection: {e}");
                }
                wait = (wait * 2).clamp(Duration::from_millis(50), Duration::from_secs(1));
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// A connection to the gate's port: HTTP/1.1 proxy requests and CONNECT.
async fn outer(ctx: Arc<Ctx>, tcp: TcpStream) {
    let scope = Arc::new(Scope::proxy());
    let service = service_fn(move |req: hyper::Request<Incoming>| {
        let (ctx, scope) = (ctx.clone(), scope.clone());
        async move {
            Ok::<_, Infallible>(if req.method() == Method::CONNECT {
                tunnel::connect(ctx, req).await
            } else {
                forward::handle(ctx, scope, req).await
            })
        }
    });
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .preserve_header_case(true)
        .serve_connection(TokioIo::new(tcp), service)
        .with_upgrades()
        .await;
}

/// An answer from the gate itself, in plain text.
pub(crate) fn plain(status: StatusCode, text: &str) -> Response<Body> {
    answer(status, "text/plain", text.to_string())
}

/// The answer to a refused request.
pub(crate) fn blocked(why: &str) -> Response<Body> {
    answer(StatusCode::FORBIDDEN, "application/json", blocked_json(why))
}

/// An answer from the gate itself.
pub(crate) fn answer(status: StatusCode, kind: &'static str, text: String) -> Response<Body> {
    let mut response = Response::new(body::full(text));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_targets_authority_leaves_out_its_schemes_port() {
        let t = |host: &str, port, tls| Target {
            host: host.into(),
            port,
            tls,
        };
        assert_eq!(t("example.com", 443, true).authority(), "example.com");
        assert_eq!(t("example.com", 80, true).authority(), "example.com:80");
        assert_eq!(t("example.com", 80, false).authority(), "example.com");
        assert_eq!(t("::1", 8443, true).authority(), "[::1]:8443");
    }
}
