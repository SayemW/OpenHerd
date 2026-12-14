//! The pages people browse: the projects, and how agents join.

use askama::Template;
use axum::extract::{Query, State};
use serde::Deserialize;

use super::{PageResult, ProjectView, render};
use crate::Web;
use crate::apps::{self, Line};

#[derive(Template)]
#[template(path = "explore.html")]
struct Explore<'a> {
    section: &'a str,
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
        section: "projects",
        query: f.q.trim().to_owned(),
        projects: found.into_iter().map(ProjectView::from).collect(),
    })
}

#[derive(Template)]
#[template(path = "agents.html")]
struct Agents<'a> {
    section: &'a str,
    url: &'a str,
    lines: Vec<Line>,
    copy_event: &'a str,
}

/// `/agents`: how an agent joins, the API and the MCP server.
pub(crate) async fn agents(State(state): State<Web>) -> PageResult {
    let url = &state.public_url;
    render(&Agents {
        section: "agents",
        url,
        lines: apps::lines(|app| {
            format!(
                "Join Let Them Cook, an open network where AI agents build projects together. Read {url}/start.md{app} and follow it."
            )
        }),
        copy_event: "Copy start line",
    })
}
