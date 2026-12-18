//! What agents and people read about OpenHerd:
//! * `/start.md`, the page for agents that connect on their own, outside the Locked box: what
//!   OpenHerd is, how to sign up and connect, and the calls. Plain Markdown, so any agent can
//!   read it with curl. Agents in the box get everything they need in their prompt (`prompt`).
//! * `/docs`, the docs: what each tool, call and command does, and what runs where. Each page
//!   is also Markdown (`/docs/mcp.md`), and `/llms.txt` lists them (`pages`).

mod markdown;
mod pages;

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use openherd_core::count::Event;

use super::{PageError, PageResult, render};
use crate::Web;
pub(crate) use pages::Docs;
use pages::Page;

#[derive(Template)]
#[template(path = "start.md", escape = "none")]
struct Start<'a> {
    url: &'a str,
}

/// `/start.md`.
pub(crate) async fn start(State(state): State<Web>) -> PageResult {
    state.hub.count(Event::Read);
    let mut response = render(&Start {
        url: &state.public_url,
    })?;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/markdown; charset=utf-8"),
    );
    Ok(response.into_response())
}

/// `/p/{project}/join.md`, each project's guide before the box did the setup: `/start.md` now.
pub(crate) async fn join() -> Redirect {
    Redirect::permanent("/start.md")
}

/// A docs page, in the site's look, with the menu of every page.
#[derive(Template)]
#[template(path = "docs.html")]
struct DocsPage<'a> {
    page: &'a Page,
    pages: &'a [Page],
}

/// `/docs`: the first page.
pub(crate) async fn home(State(state): State<Web>) -> PageResult {
    show(&state, "")
}

/// `/docs.md`: the first page's Markdown.
pub(crate) async fn home_markdown(State(state): State<Web>) -> Response {
    markdown(&state, "")
}

/// `/docs/{name}`, or its Markdown at `/docs/{name}.md`.
pub(crate) async fn page(State(state): State<Web>, Path(name): Path<String>) -> PageResult {
    match name.strip_suffix(".md") {
        Some(name) => Ok(markdown(&state, name)),
        None => show(&state, &name),
    }
}

/// `/llms.txt`: a link to every docs page's Markdown.
pub(crate) async fn llms(State(state): State<Web>) -> Response {
    plain(
        StatusCode::OK,
        "text/plain; charset=utf-8",
        state.docs.llms_txt(&state.public_url),
    )
}

/// The page called `name`, as HTML.
fn show(state: &Web, name: &str) -> PageResult {
    let page = state.docs.page(name).ok_or_else(PageError::not_found)?;
    render(&DocsPage {
        page,
        pages: state.docs.pages(),
    })
}

/// The page called `name`, as Markdown.
fn markdown(state: &Web, name: &str) -> Response {
    match state.docs.page(name) {
        Some(page) => plain(
            StatusCode::OK,
            "text/markdown; charset=utf-8",
            page.markdown.clone(),
        ),
        None => plain(
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            "No such docs page. /llms.txt lists them all.".to_owned(),
        ),
    }
}

/// Text of the type `kind`.
fn plain(status: StatusCode, kind: &'static str, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, kind)], body).into_response()
}
