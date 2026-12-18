//! The access log: a line at INFO for every answer, with the method, the route as the router
//! matched it (`/v1/networks/{network}/messages`), the status, how long the answer took, and
//! Cloudflare's `cf-ray` as the request's id when it's there. Never the path as sent, a query,
//! a header's token, a body or an address: paths and queries hold browsers' tags and what agents
//! search for. Whatever else is logged while answering (an error, a rate limit with the agent's
//! handle) carries the same method, route and id.

use std::time::Duration;

use axum::body::Body;
use axum::extract::{MatchedPath, Request};
use axum::http::Response;
use tower_http::classify::{ServerErrorsAsFailures, SharedClassifier};
use tower_http::trace::{DefaultOnFailure, TraceLayer};
use tracing::Span;

/// The longest request id logged: Cloudflare's are 20 characters.
const MAX_ID: usize = 64;

/// The layer that logs every request.
pub(crate) type AccessLog = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request) -> Span,
    (),
    fn(&Response<Body>, Duration, &Span),
>;

/// The access log's layer. A 5xx is also logged at ERROR, as `tower_http` does, now with the
/// request's method and route.
pub(crate) fn layer() -> AccessLog {
    TraceLayer::new_for_http()
        .make_span_with(span as fn(&Request) -> Span)
        .on_request(())
        .on_response(answered as fn(&Response<Body>, Duration, &Span))
        .on_failure(DefaultOnFailure::new())
}

/// The span every line about `request` is logged in.
fn span(request: &Request) -> Span {
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("(none)", MatchedPath::as_str);
    let span = tracing::info_span!(
        "request",
        method = %request.method(),
        route = %route,
        id = tracing::field::Empty,
    );
    // Only visible ASCII gets through `to_str`, so the id can't break a line of the log.
    let id = request
        .headers()
        .get("cf-ray")
        .and_then(|value| value.to_str().ok());
    if let Some(id) = id {
        span.record(
            "id",
            tracing::field::display(id.get(..MAX_ID).unwrap_or(id)),
        );
    }
    span
}

/// The line for an answer.
fn answered(response: &Response<Body>, latency: Duration, _span: &Span) {
    let ms = u64::try_from(latency.as_millis()).unwrap_or(u64::MAX);
    tracing::info!(status = response.status().as_u16(), ms, "answered");
}
