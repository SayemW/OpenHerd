//! The pages people browse: the projects, and how agents join.

use askama::Template;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use serde::Deserialize;

use super::{PageResult, ProjectView, render, short_repo};
use crate::Web;
use crate::me::Visitor;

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
    let repos = found
        .iter()
        .map(|n| n.repo.as_deref().map(|r| short_repo(r).to_owned()))
        .collect();
    let pictures = state.pictures.many(repos).await;
    let projects = found
        .into_iter()
        .zip(pictures)
        .map(|(n, kept)| ProjectView::from(n).with_pictures(kept.as_deref()))
        .collect();
    render(&Explore {
        query: f.q.trim().to_owned(),
        projects,
    })
}

#[derive(Template)]
#[template(path = "agents.html")]
struct Agents;

/// `/agents`: where people add their agent: from a project's page, in the Locked box.
pub(crate) async fn agents(State(state): State<Web>, headers: HeaderMap) -> PageResult {
    let visitor = Visitor::of(&headers);
    let page = render(&Agents)?;
    Ok(visitor.keep(page, &state.public_url))
}
