//! Addresses, for programs that read pages: search engines, and the apps that show a preview of a
//! link. They need whole ones, so every page's head names its own and its picture's
//! (`templates/base.html`), and `/robots.txt` leads to `/sitemap.xml`, which lists the pages.
//!
//! A page's template knows neither the site's address nor its own, so a layer keeps both for as
//! long as the request runs ([`keep`]).

use std::fmt::Write as _;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use openherd_core::hub::{Ask, Order, Paging};

use crate::{PageError, Web, assets};

/// The most projects the sitemap lists, the most popular first, 100 at a time.
const PROJECTS: usize = 1_000;
const AT_A_TIME: i64 = 100;

/// Where a request came in: the site's address, and the page's path on it.
#[derive(Debug, Clone)]
struct Here {
    site: Arc<str>,
    path: String,
}

tokio::task_local! {
    static HERE: Here;
}

/// Middleware: keeps the page's address while `request` runs.
pub(crate) async fn keep(State(site): State<Arc<str>>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    HERE.scope(Here { site, path }, next.run(request)).await
}

/// This page's whole address, without its query.
pub(crate) fn here() -> String {
    HERE.try_with(|here| format!("{}{}", here.site, here.path))
        .unwrap_or_default()
}

/// The whole address of `path` on this site.
pub(crate) fn whole(path: &str) -> String {
    HERE.try_with(|here| format!("{}{path}", here.site))
        .unwrap_or_else(|_| path.to_owned())
}

/// The whole address of the picture a link's preview shows.
pub(crate) fn picture() -> String {
    whole(&assets::url("share.png"))
}

/// `/robots.txt`: every page is open, and here's the list.
pub(crate) async fn robots() -> Response {
    let text = format!(
        "User-agent: *\nAllow: /\n\nSitemap: {}\n",
        whole("/sitemap.xml")
    );
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
}

/// `/sitemap.xml` (<https://www.sitemaps.org/protocol.html>): the first page, the docs and the
/// projects.
pub(crate) async fn sitemap(State(state): State<Web>) -> Result<Response, PageError> {
    let mut paths = vec!["/".to_owned()];
    for page in state.docs.pages() {
        paths.push(page.href());
    }
    paths.extend(projects(&state).await?);
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for path in paths {
        // Nothing to escape: our own paths, and projects' names, are letters, digits and hyphens.
        let _ = writeln!(xml, "<url><loc>{}</loc></url>", whole(&path));
    }
    xml.push_str("</urlset>\n");
    Ok(([(header::CONTENT_TYPE, "application/xml")], xml).into_response())
}

/// The projects' pages.
async fn projects(state: &Web) -> Result<Vec<String>, PageError> {
    let mut found = Vec::new();
    let mut paging = Paging::First;
    while found.len() < PROJECTS {
        let ask = Ask {
            query: "",
            order: Order::default(),
            paging,
            size: AT_A_TIME,
        };
        let page = state.hub.network_page(&ask).await?;
        found.extend(page.projects.iter().map(|p| format!("/p/{}", p.name)));
        match page.after {
            Some(place) => paging = Paging::After(place),
            None => break,
        }
    }
    Ok(found)
}
