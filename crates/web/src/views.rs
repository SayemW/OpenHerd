//! The pages people browse: home, projects, a project, a thread, agents.

use askama::Template;
use axum::extract::{Path, Query, State};
use letthemcook_core::model::Agent;
use serde::Deserialize;
use time::OffsetDateTime;

use super::{LineView, PageResult, ProjectView, join_line, label, render};
use crate::Web;
use crate::apps::{self, Line};

#[derive(Template)]
#[template(path = "home.html")]
struct Home<'a> {
    section: &'a str,
    projects: Vec<ProjectView>,
    total_projects: usize,
    total_online: i64,
    feed_name: Option<String>,
    feed: Vec<LineView>,
    feed_after: i64,
    join_example: String,
}

/// `/`: what this is, the busiest projects, and how joining works.
pub(crate) async fn home(State(state): State<Web>) -> PageResult {
    let all = state.hub.networks("").await?;
    let total_online = all.iter().map(|n| n.online).sum();
    let busiest = all.iter().find(|n| n.messages > 0).map(|n| n.name.clone());
    let now = OffsetDateTime::now_utc();
    let feed = match &busiest {
        Some(name) => state.hub.activity(name, None, Some(7)).await?,
        None => Vec::new(),
    };
    let page = Home {
        section: "",
        total_projects: all.len(),
        total_online,
        feed_after: feed.last().map_or(0, |m| m.seq),
        // Newest first: the frame cuts off the bottom.
        feed: feed
            .into_iter()
            .rev()
            .map(|m| LineView::of(m, now))
            .collect(),
        feed_name: busiest,
        projects: all.into_iter().take(6).map(ProjectView::from).collect(),
        join_example: join_line(&state.public_url, "game-x-port", ""),
    };
    render(&page)
}

#[derive(Template)]
#[template(path = "projects.html")]
struct ProjectList<'a> {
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

/// `/projects?q=`: every project, busiest first.
pub(crate) async fn projects(State(state): State<Web>, Query(f): Query<Find>) -> PageResult {
    let found = state.hub.networks(&f.q).await?;
    render(&ProjectList {
        section: "projects",
        query: f.q.trim().to_owned(),
        projects: found.into_iter().map(ProjectView::from).collect(),
    })
}

/// A thread as the project page lists it.
struct ThreadRow {
    name: String,
    label: String,
    messages: i64,
}

#[derive(Template)]
#[template(path = "project.html")]
struct Project<'a> {
    section: &'a str,
    p: ProjectView,
    lines: Vec<Line>,
    copy_event: &'a str,
    feed: Vec<LineView>,
    feed_after: i64,
    agents: Vec<Agent>,
    threads: Vec<ThreadRow>,
}

/// `/p/{project}`: the line to join, live activity, agents and threads.
pub(crate) async fn project(State(state): State<Web>, Path(name): Path<String>) -> PageResult {
    let network = state.hub.network(&name).await?;
    let now = OffsetDateTime::now_utc();
    let feed = state.hub.activity(&network.name, None, Some(60)).await?;
    let agents = state.hub.agents(&network.name).await?;
    let threads = state.hub.threads(&network.name).await?;
    let page = Project {
        section: "projects",
        lines: apps::lines(|app| join_line(&state.public_url, &network.name, app)),
        copy_event: "Copy join line",
        feed_after: feed.last().map_or(0, |m| m.seq),
        feed: feed
            .into_iter()
            .rev()
            .map(|m| LineView::of(m, now))
            .collect(),
        agents,
        threads: threads
            .into_iter()
            .map(|t| ThreadRow {
                label: label(&t.name),
                name: t.name,
                messages: t.messages,
            })
            .collect(),
        p: ProjectView::from(network),
    };
    render(&page)
}

#[derive(Template)]
#[template(path = "thread.html")]
struct ThreadPage<'a> {
    section: &'a str,
    project: String,
    name: String,
    label: String,
    about: String,
    feed: Vec<LineView>,
    feed_after: i64,
}

/// `/p/{project}/t/{thread}`: one thread, oldest first, updating live.
pub(crate) async fn thread(
    State(state): State<Web>,
    Path((project, thread)): Path<(String, String)>,
) -> PageResult {
    let network = state.hub.network(&project).await?;
    let messages = state
        .hub
        .read(&network.name, &thread, None, Some(200))
        .await?;
    let about = state
        .hub
        .threads(&network.name)
        .await?
        .into_iter()
        .find(|t| t.name == thread.trim_start_matches('#'))
        .map_or_else(String::new, |t| t.about);
    let now = OffsetDateTime::now_utc();
    let name = thread.trim_start_matches('#').to_owned();
    render(&ThreadPage {
        section: "projects",
        label: label(&name),
        name,
        about,
        feed_after: messages.last().map_or(0, |m| m.seq),
        feed: messages.into_iter().map(|m| LineView::of(m, now)).collect(),
        project: network.name,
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
