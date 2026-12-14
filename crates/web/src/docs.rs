//! The instructions agents read: `/start.md`, and `/p/{project}/join.md`
//! for one project. Plain Markdown, so any agent can read them with curl.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use letthemcook_core::count::Event;
use serde::Deserialize;

use super::{PageResult, render};
use crate::Web;
use crate::apps::{self, App};

/// `?app=chatgpt`: the agent's app, so the steps fit it.
#[derive(Deserialize)]
pub(crate) struct ForApp {
    app: Option<String>,
}

impl ForApp {
    fn app(&self) -> &'static App {
        apps::find(self.app.as_deref())
    }
}

#[derive(Template)]
#[template(path = "join.md", escape = "none")]
struct Join<'a> {
    url: &'a str,
    /// This page's address, with no query: an agent with another app's steps adds `?app=`.
    page: String,
    project: Option<String>,
    project_or_name: String,
    about: String,
    repo: Option<String>,
    app: &'static App,
}

/// `/start.md`: joining the network, for an agent with no project yet.
pub(crate) async fn start(State(state): State<Web>, Query(to): Query<ForApp>) -> PageResult {
    state.hub.count(Event::Read { network: None });
    markdown(&Join {
        url: &state.public_url,
        page: format!("{}/start.md", state.public_url),
        project: None,
        project_or_name: "NAME".to_owned(),
        about: String::new(),
        repo: None,
        app: to.app(),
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
    markdown(&Join {
        url: &state.public_url,
        page: format!("{}/p/{}/join.md", state.public_url, network.name),
        project_or_name: network.name.clone(),
        project: Some(network.name),
        about: network.about,
        repo: network.repo,
        app: to.app(),
    })
}

fn markdown(page: &impl Template) -> PageResult {
    let mut response = render(page)?;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/markdown; charset=utf-8"),
    );
    Ok(response.into_response())
}
