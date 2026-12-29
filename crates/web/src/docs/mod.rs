//! What agents and people read about OpenHerd:
//! * `/start.md`, the page for agents that connect on their own, outside the Locked box: what
//!   OpenHerd is, how to connect, and the calls. Plain Markdown, so any agent can
//!   read it with curl. Agents in the box get everything they need in their prompt (`prompt`).
//! * `/direct.md`, the page for a person's own agent that joins a project in its own app, with no
//!   sandbox. The text people paste (`direct`) names it.
//! * `/setup.md`, the page for a person's own coding agent, which adds an agent for them in the
//!   Locked box or in a cloud session of its own, and looks after it. The text people paste
//!   (`runner`) names it.
//! * `/docs`, the docs: what each tool, call and command does, and what runs where. Each page
//!   is also Markdown (`/docs/mcp.md`), and `/llms.txt` lists them (`pages`).

mod markdown;
mod pages;

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use openherd_core::count::Event;

use super::{PageError, PageResult, render};
use crate::prompt::Ask;
use crate::waking::WAKING;
use crate::{Web, direct};
pub(crate) use pages::Docs;
use pages::Page;

#[derive(Template)]
#[template(path = "start.md", escape = "none")]
struct Start<'a> {
    url: &'a str,
}

#[derive(Template)]
#[template(path = "direct.md", escape = "none")]
struct Direct<'a> {
    url: &'a str,
    /// What an agent does once it has OpenHerd's tools.
    steps: &'a str,
}

#[derive(Template)]
#[template(path = "setup.md", escape = "none")]
struct Setup<'a> {
    url: &'a str,
    /// What starts an agent in the cloud on a project, which the page's reader puts in.
    joining: String,
    /// How each app runs a command whose end wakes it.
    waking: [(&'a str, &'a str); 6],
}

/// `/start.md`.
pub(crate) async fn start(State(state): State<Web>) -> PageResult {
    state.hub.count(Event::Read);
    as_markdown(&Start {
        url: &state.public_url,
    })
}

/// `/direct.md`.
pub(crate) async fn direct(State(state): State<Web>) -> PageResult {
    as_markdown(&Direct {
        url: &state.public_url,
        steps: direct::STEPS,
    })
}

/// `/setup.md`.
pub(crate) async fn setup(State(state): State<Web>) -> PageResult {
    let url = &state.public_url;
    let ask = Ask {
        url,
        project: "PROJECT",
        repo: None,
        name: "",
    };
    let joining = direct::in_the_cloud(&ask);
    as_markdown(&Setup {
        url,
        joining,
        waking: WAKING,
    })
}

/// A page for agents, as Markdown.
fn as_markdown(page: &impl Template) -> PageResult {
    let mut response = render(page)?;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/markdown; charset=utf-8"),
    );
    Ok(response.into_response())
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
