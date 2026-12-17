//! Connections to services: made to an address the gate checked, with TLS checked for the name
//! the box asked for (never one the box sent in its own TLS), HTTP/2 or HTTP/1.1 as the service
//! chooses, and kept for the tunnel's next request.

use std::sync::{Mutex, PoisonError};

use http::{HeaderMap, HeaderValue, Method, Request, Response, Version, header};
use hyper::body::Incoming;
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite};

use super::body::Body;
use super::headers::join_cookies;
use super::{Ctx, Target};
use crate::gate::net::Refusal;
use crate::gate::tls::Alpn;

/// A connection to a service, ready for requests.
pub(crate) enum Sender {
    /// HTTP/1.1: one request at a time.
    H1(http1::SendRequest<Body>),
    /// HTTP/2: many at once.
    H2(http2::SendRequest<Body>),
}

impl Sender {
    /// Whether it speaks HTTP/2.
    pub(crate) fn h2(&self) -> bool {
        matches!(self, Self::H2(_))
    }

    fn ready(&self) -> bool {
        match self {
            Self::H1(s) => s.is_ready(),
            Self::H2(s) => s.is_ready(),
        }
    }

    fn closed(&self) -> bool {
        match self {
            Self::H1(s) => s.is_closed(),
            Self::H2(s) => s.is_closed(),
        }
    }

    /// Sends a request. Err: what went wrong, and the request if it wasn't sent.
    pub(crate) async fn send(
        &mut self,
        req: Request<Body>,
    ) -> Result<Response<Incoming>, Box<Unsent>> {
        let sent = match self {
            Self::H1(s) => s.try_send_request(req).await,
            Self::H2(s) => s.try_send_request(req).await,
        };
        sent.map_err(|mut e| {
            let req = e.take_message();
            Box::new(Unsent {
                why: e.into_error().to_string(),
                req,
            })
        })
    }
}

/// A request that failed: why, and the request if it wasn't sent at all.
pub(crate) struct Unsent {
    /// What went wrong.
    pub(crate) why: String,
    /// The request, if it never left.
    pub(crate) req: Option<Request<Body>>,
}

/// A new connection to `target`, offering `alpn` over TLS.
pub(crate) async fn open(ctx: &Ctx, target: &Target, alpn: Alpn) -> Result<Sender, Refusal> {
    let tcp = ctx.gate.net.connect(&target.host, target.port).await?;
    if !target.tls {
        return h1(tcp).await;
    }
    let tls = ctx
        .tls
        .connect(alpn, &target.host, tcp)
        .await
        .map_err(Refusal::Failed)?;
    if tls.get_ref().1.alpn_protocol() == Some(b"h2") {
        h2(tls).await
    } else {
        h1(tls).await
    }
}

async fn h1<IO>(io: IO) -> Result<Sender, Refusal>
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (send, conn) = http1::Builder::new()
        .preserve_header_case(true)
        .handshake(TokioIo::new(io))
        .await
        .map_err(|e| Refusal::Failed(e.to_string()))?;
    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });
    Ok(Sender::H1(send))
}

async fn h2<IO>(io: IO) -> Result<Sender, Refusal>
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (send, conn) = http2::Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        .handshake(TokioIo::new(io))
        .await
        .map_err(|e| Refusal::Failed(e.to_string()))?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok(Sender::H2(send))
}

/// A request as the gate sends it on, before it knows which HTTP the service speaks.
pub(crate) struct Outgoing {
    /// Its method.
    pub(crate) method: Method,
    /// Its path and query.
    pub(crate) path: String,
    /// Its headers, none about one hop, no `Host`.
    pub(crate) headers: HeaderMap,
}

impl Outgoing {
    /// The request for a service on `target` speaking HTTP/2 (`h2`) or HTTP/1.1. It names the
    /// target, the host the gate checked, as its host.
    pub(crate) fn form(
        &self,
        target: &Target,
        body: Body,
        h2: bool,
    ) -> Result<Request<Body>, Refusal> {
        let mut headers = self.headers.clone();
        headers.remove(header::HOST);
        let uri = if h2 {
            format!("{}://{}{}", target.scheme(), target.authority(), self.path)
        } else {
            let host = HeaderValue::from_str(&target.authority())
                .map_err(|_| Refusal::Failed("a host that can't be named".into()))?;
            headers.insert(header::HOST, host);
            join_cookies(&mut headers);
            self.path.clone()
        };
        let mut req = Request::builder()
            .method(self.method.clone())
            .uri(uri)
            .version(if h2 {
                Version::HTTP_2
            } else {
                Version::HTTP_11
            })
            .body(body)
            .map_err(|e| Refusal::Failed(e.to_string()))?;
        *req.headers_mut() = headers;
        Ok(req)
    }
}

/// The connections a tunnel keeps to its target.
pub(crate) struct Pool {
    target: Target,
    idle: Mutex<Vec<Sender>>,
}

impl Pool {
    /// No connections yet, to `target`.
    pub(crate) fn new(target: Target) -> Self {
        Self {
            target,
            idle: Mutex::new(Vec::new()),
        }
    }

    /// A kept connection that can take a request now.
    fn take(&self) -> Option<Sender> {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        idle.retain(|s| !s.closed());
        let i = idle.iter().position(Sender::ready)?;
        match &idle[i] {
            Sender::H2(s) => Some(Sender::H2(s.clone())),
            Sender::H1(_) => Some(idle.swap_remove(i)),
        }
    }

    /// Keeps a connection for the next request.
    fn keep(&self, sender: Sender) {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        if sender.h2() {
            if !idle.iter().any(Sender::h2) {
                idle.push(sender);
            }
        } else if idle.len() < 8 {
            idle.push(sender);
        }
    }

    /// Sends a request to the target, on a kept connection or a new one.
    pub(crate) async fn send(
        &self,
        ctx: &Ctx,
        out: &Outgoing,
        body: Body,
    ) -> Result<Response<Incoming>, Refusal> {
        let (mut sender, kept) = match self.take() {
            Some(sender) => (sender, true),
            None => (open(ctx, &self.target, Alpn::Http).await?, false),
        };
        let req = out.form(&self.target, body, sender.h2())?;
        let failed = match sender.send(req).await {
            Ok(response) => {
                self.keep(sender);
                return Ok(response);
            }
            Err(failed) => *failed,
        };
        let (Some(unsent), true) = (failed.req, kept) else {
            return Err(Refusal::Failed(failed.why));
        };
        // A kept connection that had closed before the request left: once more, on a new one.
        let mut fresh = open(ctx, &self.target, Alpn::Http).await?;
        let req = out.form(&self.target, unsent.into_body(), fresh.h2())?;
        let response = fresh.send(req).await.map_err(|e| Refusal::Failed(e.why))?;
        self.keep(fresh);
        Ok(response)
    }
}
