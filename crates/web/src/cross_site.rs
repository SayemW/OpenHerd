//! The cross-site guard: other websites can't send our forms.
//!
//! A page on any site can hold a form that posts to `/new`, or a script that does. The
//! visitor's browser sends it from the visitor's own address and with our cookie, so another
//! site could start projects in its visitors' names, each past our limit per address. CORS
//! doesn't stop it: a plain form post needs no permission. Browsers say where a request comes
//! from, though, so the site refuses any request that could change something (any method but
//! `GET`, `HEAD`, `OPTIONS` and `TRACE`) that a browser says came from somewhere else.
//!
//! This is the check Go's `net/http` `CrossOriginProtection` makes. `Sec-Fetch-Site`, which
//! every current browser sends, decides when it's there: only `same-origin` (our own pages,
//! under any of the site's addresses) and `none` (typed or bookmarked) pass. Browsers too old
//! to send it still send `Origin` with a form post, and it must be this site's (`PUBLIC_URL`).
//! A request with neither comes from a program, like curl, that no other site can drive, so it
//! passes.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use reqwest::Url;

use crate::PageError;

/// This site's origin, as browsers write it in `Origin`, like `https://openherd.ai`.
#[derive(Debug, Clone)]
pub(crate) struct OurOrigin(Arc<str>);

impl OurOrigin {
    /// The origin of `public_url`, the site's address.
    pub(crate) fn of(public_url: &str) -> Self {
        let origin = match Url::parse(public_url).map(|url| url.origin()) {
            Ok(origin) if origin.is_tuple() => origin.ascii_serialization(),
            _ => public_url.trim_end_matches('/').to_owned(),
        };
        Self(origin.into())
    }
}

/// Middleware: passes a request on unless it could change something and the browser says
/// another site sent it. Those get a page saying where the form works.
pub(crate) async fn refuse_cross_site(
    State(ours): State<OurOrigin>,
    request: Request,
    next: Next,
) -> Response {
    if request.method().is_safe() || !from_elsewhere(request.headers(), &ours) {
        return next.run(request).await;
    }
    let (method, path) = (request.method(), request.uri().path());
    tracing::info!(%method, path, "refused a request from another site");
    PageError {
        status: StatusCode::FORBIDDEN,
        heading: "Sent from another site",
        message: format!(
            "This form works only on {site} itself. Open {site}/new and send it from there.",
            site = ours.0
        ),
    }
    .into_response()
}

/// Whether the browser that sent `headers` says the request came from a page that isn't ours.
fn from_elsewhere(headers: &HeaderMap, ours: &OurOrigin) -> bool {
    const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
    if let Some(site) = headers.get(SEC_FETCH_SITE) {
        return !matches!(site.as_bytes(), b"same-origin" | b"none");
    }
    headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.as_bytes() != ours.0.as_bytes())
}
