//! One request from the box: read as the rules need it, decided, logged, sent on with the
//! rules' changes, and its answer brought back through the rules.

use std::sync::Arc;

use bytes::Bytes;
use http::request::Parts;
use http::{HeaderValue, Method, Request, Response, StatusCode, Version, header};
use hyper::body::Incoming;

use super::body::{self, Body, LIMIT};
use super::headers::{hop_free, websocket};
use super::upstream::{Outgoing, Pool};
use super::{Ctx, Scope, Target, blocked, plain, scrub, ws};
use crate::gate::net::{LOCAL, Refusal, bare};
use crate::gate::rules::{self, Req, Verdict, answer};
use crate::gate::state::{Gate, Line};

/// Serves one request from the box.
pub(crate) async fn handle(
    ctx: Arc<Ctx>,
    scope: Arc<Scope>,
    mut req: Request<Incoming>,
) -> Response<Body> {
    if req.method() == http::Method::CONNECT {
        return plain(
            StatusCode::METHOD_NOT_ALLOWED,
            "the gate opens tunnels on its own port only",
        );
    }
    let target = match target(&scope, &req) {
        Ok(target) => target,
        Err(why) => return plain(StatusCode::BAD_REQUEST, &why),
    };
    let upgrade = (req.version() == Version::HTTP_11 && websocket(req.headers()))
        .then(|| hyper::upgrade::on(&mut req));
    let (parts, incoming) = req.into_parts();
    let mut rq = rules_req(&parts, &target);
    let taken = match take_body(&ctx.gate, &mut rq, incoming).await {
        Ok(read) => read,
        Err(response) => return response,
    };
    let before = ctx.gate.signs_in(&rq.host).then(|| rq.clone());
    let Some((verdict, mut rq, wanted)) = decide(&ctx.gate, rq).await else {
        return plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the gate's check stopped",
        );
    };
    if let Some(answer) = stopped(verdict, &rq, upgrade.is_some()) {
        return answer;
    }
    let again = before.zip(taken.read()).map(|(before, raw)| Again {
        method: parts.method.clone(),
        before,
        raw,
    });
    // A connection's answers come plain, for the gate to put its placeholders back in.
    let plain_answer = wanted || !rq.swapped.is_empty();
    let (out, body) = outgoing(&parts.method, &rq, taken, plain_answer, upgrade.is_some());
    if let Some(on_client) = upgrade {
        return ws::open_socket(ctx, &target, &out, body, on_client).await;
    }
    let fresh;
    let pool = if let Some((_, pool)) = &scope.tunnel {
        pool
    } else {
        fresh = Pool::new(target.clone());
        &fresh
    };
    let sent = pool.send(&ctx, &out, body).await;
    match signed_again(&ctx, pool, &mut rq, again, sent).await {
        Ok(response) if wanted => rewritten(&ctx.gate, rq, response).await,
        Ok(response) if !rq.swapped.is_empty() => scrub::answer(response, &rq.swapped).await,
        Ok(response) => onward(response, body::stream),
        Err(refusal) => refused(&ctx.gate, &rq, &refusal),
    }
}

/// The answer to `rq`, refused: JSON, as APIs give. Git shows the person an error's text only if
/// it's plain, and says just "403" otherwise.
fn block(rq: &Req, why: &str) -> Response<Body> {
    let git = rq
        .header("user-agent")
        .is_some_and(|agent| agent.starts_with("git/"));
    if git {
        plain(
            StatusCode::FORBIDDEN,
            &format!("blocked by the OpenHerd gate: {why}"),
        )
    } else {
        blocked(why)
    }
}

/// The gate's own answer in place of sending the request on: its refusal, an answer of its own,
/// or a WebSocket that would carry a connection's secret (the gate doesn't put placeholders back
/// in a socket's messages).
fn stopped(verdict: Verdict, rq: &Req, upgrade: bool) -> Option<Response<Body>> {
    match verdict {
        Verdict::Refuse(why) => Some(block(rq, &why)),
        Verdict::Answer(json, _) => Some(super::answer(StatusCode::OK, "application/json", json)),
        Verdict::Allow(_) if upgrade && !rq.swapped.is_empty() => Some(block(
            rq,
            "the gate opens no WebSocket with a connection's key in it: it couldn't keep the key \
             out of what the service sends back",
        )),
        Verdict::Allow(_) => None,
    }
}

/// A request to a host the gate signs in to with a sign-in it refreshes, as it came from the box
/// (before the rules put the sign-in in), to send again.
struct Again {
    method: Method,
    before: Req,
    raw: Bytes,
}

/// A sign-in the gate refreshes (a connection's, or Codex's from `openherd login codex`) that its
/// service turned down (401): the gate refreshes it and sends the request again, once, with the
/// new one. Any other answer, or one the gate can't send again (a streamed body, or no new
/// sign-in), passes as it came.
async fn signed_again(
    ctx: &Arc<Ctx>,
    pool: &Pool,
    rq: &mut Req,
    again: Option<Again>,
    sent: Result<Response<Incoming>, Refusal>,
) -> Result<Response<Incoming>, Refusal> {
    let Some(sign_in) = &rq.connection else {
        return sent;
    };
    if !matches!(&sent, Ok(r) if r.status() == StatusCode::UNAUTHORIZED) {
        return sent;
    }
    ctx.gate.turned_down(sign_in);
    let Some(again) = again else {
        return sent;
    };
    let Some((Verdict::Allow(_), fresh, _)) = decide(&ctx.gate, again.before).await else {
        return sent;
    };
    if fresh.headers == rq.headers {
        return sent;
    }
    let (out, body) = outgoing(&again.method, &fresh, Taken::Read(again.raw), true, false);
    // The answer gets placeholders back for the new sign-in too.
    rq.swapped.extend(fresh.swapped);
    pool.send(ctx, &out, body).await
}

/// Where a request goes: its tunnel's target, or (on the proxy's port) the host its URI names.
fn target(scope: &Scope, req: &Request<Incoming>) -> Result<Target, String> {
    let uri = req.uri();
    if let Some((target, _)) = &scope.tunnel {
        if uri.scheme_str().is_some_and(|s| s != target.scheme()) {
            return Err("the request's scheme isn't its tunnel's".into());
        }
        return Ok(target.clone());
    }
    let tls = match uri.scheme_str() {
        Some("http") => false,
        Some("https") => true,
        _ => return Err("the gate is a proxy: ask it for a whole URL, or CONNECT".into()),
    };
    let host = uri.host().map(bare).filter(|h| !h.is_empty());
    let host = host.ok_or("the URL names no host")?;
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    Ok(Target { host, port, tls })
}

/// The request as the rules read it.
fn rules_req(parts: &Parts, target: &Target) -> Req {
    Req {
        method: parts.method.as_str().to_string(),
        scheme: target.scheme().to_string(),
        host: target.host.clone(),
        path: parts
            .uri
            .path_and_query()
            .map_or_else(|| "/".to_string(), |p| p.as_str().to_string()),
        headers: parts.headers.clone(),
        authority: parts.uri.authority().map(|a| a.as_str().to_string()),
        body: Vec::new(),
        body_changed: false,
        bad_header: false,
        connection: None,
        swapped: Vec::new(),
    }
}

/// A request's body: read whole (as it came), or still to stream.
enum Taken {
    /// Read whole, as it came; the rules have it decoded.
    Read(Bytes),
    /// Not read: streamed on as it comes.
    Stream(Incoming),
}

impl Taken {
    /// The body, if it was read whole.
    fn read(&self) -> Option<Bytes> {
        match self {
            Self::Read(raw) => Some(raw.clone()),
            Self::Stream(_) => None,
        }
    }
}

/// The body, read whole and decoded where the rules read it, or to a host a sign-in the gate
/// refreshes goes to (to send again with a new sign-in). Err: the answer for a body the gate
/// can't read.
async fn take_body(gate: &Gate, rq: &mut Req, incoming: Incoming) -> Result<Taken, Response<Body>> {
    if !rules::reads_body(&rq.host, &rq.path) && !gate.signs_in(&rq.host) {
        return Ok(Taken::Stream(incoming));
    }
    let refuse = |why: String| {
        let why = format!("the gate reads this request's body, and {why}");
        log(gate, rq, false, &why);
        Err(blocked(&why))
    };
    let raw = match body::read(incoming, LIMIT).await {
        Ok(raw) => raw,
        Err(why) => return refuse(why),
    };
    let encoding = rq.header("content-encoding");
    match body::decode(&raw, encoding.as_deref()) {
        Ok(plain) => rq.body = plain,
        Err(why) => return refuse(why),
    }
    Ok(Taken::Read(raw))
}

/// The rules' decision, its changes, and whether the answer is read too; logged.
async fn decide(gate: &Arc<Gate>, mut rq: Req) -> Option<(Verdict, Req, bool)> {
    let gate = gate.clone();
    tokio::task::spawn_blocking(move || {
        let verdict = rules::decide(&gate, &mut rq);
        let (ok, why) = verdict.said();
        log(&gate, &rq, ok, why);
        let wanted = matches!(verdict, Verdict::Allow(_)) && answer::wanted(&gate, &rq);
        (verdict, rq, wanted)
    })
    .await
    .ok()
}

/// A request's line in the log.
fn log(gate: &Gate, rq: &Req, ok: bool, why: &str) {
    gate.log.request(&Line {
        ok,
        method: &rq.method,
        host: &rq.pretty_host(),
        path: &rq.path,
        why,
    });
}

/// The request as it goes on: the rules' headers without those about one hop, and its body
/// (as changed, as read, or streamed).
fn outgoing(
    method: &Method,
    rq: &Req,
    taken: Taken,
    wanted: bool,
    upgrade: bool,
) -> (Outgoing, Body) {
    let mut headers = hop_free(&rq.headers, upgrade);
    let chunked = rq.headers.contains_key(header::TRANSFER_ENCODING);
    let body = if rq.body_changed {
        headers.remove(header::CONTENT_ENCODING);
        headers.insert(header::CONTENT_LENGTH, rq.body.len().into());
        body::full(rq.body.clone())
    } else {
        match taken {
            Taken::Read(raw) => {
                // Its length, as read (a GET with no body, a WebSocket's say, gets none).
                if !raw.is_empty() || headers.contains_key(header::CONTENT_LENGTH) || chunked {
                    headers.insert(header::CONTENT_LENGTH, raw.len().into());
                }
                body::full(raw)
            }
            Taken::Stream(incoming) => {
                if chunked {
                    // Framed by chunks: its length is the chunks', never a header beside them.
                    headers.remove(header::CONTENT_LENGTH);
                }
                body::stream(incoming)
            }
        }
    };
    if wanted {
        // The gate reads the answer: it asks for it plain.
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("identity"),
        );
    }
    if upgrade && rules::models::service(&rq.host).is_some() {
        // The gate reads this WebSocket's messages: plain, with no compression.
        headers.remove(header::SEC_WEBSOCKET_EXTENSIONS);
    }
    let out = Outgoing {
        method: method.clone(),
        path: rq.path.clone(),
        headers,
    };
    (out, body)
}

/// A service's answer, passed on as it comes.
pub(crate) fn onward(response: Response<Incoming>, body: fn(Incoming) -> Body) -> Response<Body> {
    let upgrade = response.status() == StatusCode::SWITCHING_PROTOCOLS;
    let (mut parts, incoming) = response.into_parts();
    parts.headers = hop_free(&parts.headers, upgrade);
    parts.version = Version::HTTP_11;
    Response::from_parts(parts, body(incoming))
}

/// A service's answer, read whole and passed through the rules.
async fn rewritten(gate: &Arc<Gate>, rq: Req, response: Response<Incoming>) -> Response<Body> {
    let (mut parts, incoming) = response.into_parts();
    let fail = |why: String| {
        plain(
            StatusCode::BAD_GATEWAY,
            &format!("the gate reads this answer, and {why}"),
        )
    };
    let raw = match body::read(incoming, LIMIT).await {
        Ok(raw) => raw,
        Err(why) => return fail(why),
    };
    let encoding = parts
        .headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok());
    let decoded = match body::decode(&raw, encoding) {
        Ok(decoded) => decoded,
        Err(why) => return fail(why),
    };
    let gate = gate.clone();
    let Ok((changed, decoded)) =
        tokio::task::spawn_blocking(move || (answer::rewrite(&gate, &rq, &decoded), decoded)).await
    else {
        return fail("its check stopped".into());
    };
    let out = match changed {
        Some(changed) if changed.withheld => {
            parts.status = StatusCode::BAD_GATEWAY;
            changed.body
        }
        Some(changed) => changed.body,
        None => decoded,
    };
    parts.headers = hop_free(&parts.headers, false);
    parts.headers.remove(header::CONTENT_ENCODING);
    parts
        .headers
        .insert(header::CONTENT_LENGTH, out.len().into());
    parts.version = Version::HTTP_11;
    Response::from_parts(parts, body::full(out))
}

/// The answer when the gate couldn't connect: refused (this computer or its network), or failed.
pub(crate) fn refused(gate: &Gate, rq: &Req, refusal: &Refusal) -> Response<Body> {
    match refusal {
        Refusal::Local => {
            log(gate, rq, false, LOCAL);
            block(rq, LOCAL)
        }
        Refusal::Failed(why) => plain(
            StatusCode::BAD_GATEWAY,
            &format!("The gate couldn't reach {}: {why}", rq.host),
        ),
    }
}
