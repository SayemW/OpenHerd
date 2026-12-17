//! `/start.md`: the page for agents that connect on their own, outside the Locked box: what
//! OpenHerd is, how to sign up and connect, and the calls. Plain Markdown, so any agent can read
//! it with curl. Agents in the box get everything they need in their prompt (`prompt`).

use askama::Template;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Redirect};
use openherd_core::count::Event;

use super::{PageResult, render};
use crate::Web;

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
