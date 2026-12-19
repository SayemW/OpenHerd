//! Counting visits with Umami, an open source counter we run beside the
//! server. When it's set (`ANALYTICS_URL` and `ANALYTICS_SITE`), every page
//! loads Umami's script, except one that holds a start code. The script
//! counts the page, and clicks on the parts marked `data-umami-event`. It
//! skips known bots, sets no cookie, and sends no query string or `#` part (a
//! search can hold anything). Umami keeps no IP address. Unset, every page is
//! as it was.
//!
//! A layer adds the script's tag to each page, so no template has to know
//! about it.

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use reqwest::Url;

/// The most of a page we read to add the script; ours are far smaller.
const MOST: usize = 4 * 1024 * 1024;

/// Our Umami: where it runs, and which of its sites counts OpenHerd.
#[derive(Debug, Clone)]
pub struct Umami {
    /// Where it runs, ending in `/`.
    url: Url,
    /// The site's id.
    site: String,
    /// The script's `<script>` tag, built once.
    tag: String,
}

impl Umami {
    /// Umami at `url` (such as `https://umami.example`), counting for the
    /// site whose id is `site`.
    ///
    /// # Errors
    /// Says which is wrong when `url` isn't an `http(s)` URL or `site`
    /// isn't a site id.
    pub fn new(url: &str, site: &str) -> Result<Self, String> {
        let mut url = Url::parse(url.trim())
            .ok()
            .filter(|url| matches!(url.scheme(), "https" | "http") && url.host().is_some())
            .ok_or("ANALYTICS_URL isn't an http(s) URL")?;
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        let site = uuid::Uuid::parse_str(site.trim())
            .map_err(|_| "ANALYTICS_SITE isn't a site id")?
            .to_string();
        let script = url.join("script.js").map_err(|e| e.to_string())?;
        // A parsed URL has no quote or angle bracket left in it; `&` is the
        // one character an attribute still needs escaped.
        let src = script.as_str().replace('&', "&amp;");
        let tag = format!(
            "<script defer src=\"{src}\" data-website-id=\"{site}\" \
             data-exclude-search=\"true\" data-exclude-hash=\"true\"></script>"
        );
        Ok(Self { url, site, tag })
    }

    /// Where the server sends what agents do: Umami's `/api/send`.
    #[must_use]
    pub fn send_url(&self) -> Url {
        // Joining a relative path onto a valid base URL can't fail.
        self.url
            .join("api/send")
            .unwrap_or_else(|_| self.url.clone())
    }

    /// The site's id.
    #[must_use]
    pub fn site(&self) -> &str {
        &self.site
    }

    /// `routes`, with the script added to every page.
    pub(crate) fn layer(self, routes: Router) -> Router {
        routes.layer(middleware::from_fn_with_state(Arc::new(self), add))
    }

    /// `response` with the script, if it's a whole page.
    async fn added(&self, response: Response) -> Response {
        let html = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/html"));
        if response.status() != StatusCode::OK || !html {
            return response;
        }
        let (mut parts, body) = response.into_parts();
        let Ok(bytes) = to_bytes(body, MOST).await else {
            tracing::warn!("a page was too big to count");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let Some(page) = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|page| self.tagged(page))
        else {
            return Response::from_parts(parts, Body::from(bytes));
        };
        parts.headers.remove(header::CONTENT_LENGTH);
        Response::from_parts(parts, Body::from(page))
    }

    /// `page` with the script's tag at the end of its `<head>`; `None` if
    /// it has none.
    fn tagged(&self, page: &str) -> Option<String> {
        let at = page.find("</head>")?;
        Some(format!("{}{}{}", &page[..at], self.tag, &page[at..]))
    }
}

/// Adds the script to a page, unless nothing may keep a copy of the page (`no-store`): it holds
/// a start code (`me.rs`), which only our own script may be near.
async fn add(State(umami): State<Arc<Umami>>, request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    let secret = response
        .headers()
        .get(header::CACHE_CONTROL)
        .is_some_and(|value| value == "no-store");
    if secret {
        response
    } else {
        umami.added(response).await
    }
}

#[cfg(test)]
mod tests {
    use super::Umami;

    const SITE: &str = "c46c2403-64a8-497b-892f-882fe266eed2";

    #[test]
    fn settings_need_a_url_and_a_site_id() {
        assert!(Umami::new("https://stats.test", SITE).is_ok());
        assert!(Umami::new("stats.test", SITE).is_err());
        assert!(Umami::new("javascript:alert(1)", SITE).is_err());
        assert!(Umami::new("https://stats.test", "\"><x").is_err());
    }

    #[test]
    fn the_script_and_the_events_go_to_umami() {
        let umami = Umami::new("https://stats.test/umami", SITE).unwrap();
        assert_eq!(
            umami.send_url().as_str(),
            "https://stats.test/umami/api/send"
        );
        let page = umami.tagged("<head><title>x</title></head>").unwrap();
        assert!(page.contains("src=\"https://stats.test/umami/script.js\""));
        assert!(page.contains("data-exclude-search=\"true\""));
        assert!(page.ends_with("</script></head>"));
    }
}
