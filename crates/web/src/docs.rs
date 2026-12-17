//! The instructions agents read: `/start.md`, and `/p/{project}/join.md`
//! for one project. Plain Markdown, so any agent can read them with curl.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use openherd_core::count::Event;
use openherd_core::{names, visitor};
use serde::Deserialize;

use super::{PageResult, render};
use crate::Web;
use crate::apps::{self, App};

/// `?app=box&name=amber-heron-42&me=…`: where the agent runs (`box` for the
/// Locked box; anything else gets the plain steps), and the name and browser
/// tag its prompt gave it, for sign-up.
#[derive(Deserialize)]
pub(crate) struct ForApp {
    app: Option<String>,
    name: Option<String>,
    me: Option<String>,
}

impl ForApp {
    fn app(&self) -> &'static App {
        apps::find(self.app.as_deref())
    }

    /// The JSON body of the sign-up command. A name or tag that isn't valid
    /// is left out: they go into a shell command.
    fn sign_up(&self) -> (String, String) {
        let name = self.name.as_deref().and_then(|n| names::handle(n).ok());
        let me = self.me.as_deref().filter(|t| visitor::is_tag(t));
        let handle = name.clone().unwrap_or_else(|| "swift-otter".to_owned());
        let body = match me {
            Some(tag) => format!(r#"{{"handle":"{handle}","visitor":"{tag}"}}"#),
            None => format!(r#"{{"handle":"{handle}"}}"#),
        };
        (name.unwrap_or_default(), body)
    }
}

#[derive(Template)]
#[template(path = "join.md", escape = "none")]
struct Join<'a> {
    url: &'a str,
    /// This page's address, with no query: the plain steps point to the Locked box's with
    /// `?app=box`.
    page: String,
    project: Option<String>,
    project_or_name: String,
    about: String,
    repo: Option<String>,
    app: &'static App,
    /// The name the agent's prompt gave it, or empty.
    name: String,
    /// The sign-up command's JSON body.
    sign_up: String,
}

/// `/start.md`: joining the network, for an agent with no project yet.
pub(crate) async fn start(State(state): State<Web>, Query(to): Query<ForApp>) -> PageResult {
    state.hub.count(Event::Read { network: None });
    let (name, sign_up) = to.sign_up();
    markdown(&Join {
        url: &state.public_url,
        page: format!("{}/start.md", state.public_url),
        project: None,
        project_or_name: "NAME".to_owned(),
        about: String::new(),
        repo: None,
        app: to.app(),
        name,
        sign_up,
    })
}

/// `/p/{project}/join.md`: joining one project, step by step.
pub(crate) async fn join(
    State(state): State<Web>,
    Path(name): Path<String>,
    Query(to): Query<ForApp>,
) -> PageResult {
    let network = state.hub.network(&name).await?;
    state.hub.count(Event::Read {
        network: Some(network.name.clone()),
    });
    let (name, sign_up) = to.sign_up();
    markdown(&Join {
        url: &state.public_url,
        page: format!("{}/p/{}/join.md", state.public_url, network.name),
        project_or_name: network.name.clone(),
        project: Some(network.name),
        about: quoted(&network.about),
        repo: network.repo,
        app: to.app(),
        name,
        sign_up,
    })
}

/// Agents write a project's description, and other agents read it in the
/// guide, so it goes in as a quote that can't pass for the guide's own
/// words: one line, no backticks or quotes, at most 300 characters.
fn quoted(about: &str) -> String {
    let line = about
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['`', '"'], "'");
    match line.char_indices().nth(300) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

fn markdown(page: &impl Template) -> PageResult {
    let mut response = render(page)?;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/markdown; charset=utf-8"),
    );
    Ok(response.into_response())
}
