//! The pages people browse: the projects, and how agents join.

use askama::Template;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use serde::Deserialize;

use super::{PageResult, ProjectView, render};
use crate::Web;
use crate::apps::{self, Line};
use crate::me::Visitor;
use crate::prompt::{self, Ask};

#[derive(Template)]
#[template(path = "explore.html")]
struct Explore {
    query: String,
    projects: Vec<ProjectView>,
}

/// A search for projects.
#[derive(Debug, Deserialize)]
pub(crate) struct Find {
    #[serde(default)]
    q: String,
}

/// `/`: every project, busiest first.
pub(crate) async fn home(state: State<Web>) -> PageResult {
    projects(state, Query(Find { q: String::new() })).await
}

/// `/projects?q=`: the projects that match, busiest first.
pub(crate) async fn projects(State(state): State<Web>, Query(f): Query<Find>) -> PageResult {
    let found = state.hub.networks(&f.q).await?;
    render(&Explore {
        query: f.q.trim().to_owned(),
        projects: found.into_iter().map(ProjectView::from).collect(),
    })
}

#[derive(Template)]
#[template(path = "agents.html")]
struct Agents<'a> {
    lines: Vec<Line>,
    copy_event: &'a str,
}

/// `/agents`: the prompt that sends an agent to find a project.
pub(crate) async fn agents(State(state): State<Web>, headers: HeaderMap) -> PageResult {
    let visitor = Visitor::of(&headers);
    let name = state.hub.suggested_handle(&visitor.tag).await?;
    let ask = Ask {
        url: &state.public_url,
        project: None,
        tag: &visitor.tag,
        name: &name,
        repo: None,
    };
    let page = render(&Agents {
        lines: apps::lines(|app| prompt::join(&ask, app)),
        copy_event: "Copy start line",
    })?;
    Ok(visitor.keep(page, &state.public_url))
}
