//! `/p/{project}/search?q=`: everything said in a project, searched.

use askama::Template;
use axum::extract::{Path, Query, State};
use letthemcook_core::hub::SearchQuery;
use serde::Deserialize;
use time::OffsetDateTime;

use super::{LineView, PageResult, render};
use crate::Web;

/// What to look for.
#[derive(Debug, Deserialize)]
pub(crate) struct Find {
    #[serde(default)]
    q: String,
}

#[derive(Template)]
#[template(path = "search.html")]
struct SearchPage<'a> {
    section: &'a str,
    project: String,
    /// The project's lead, whose name the results colour.
    lead: String,
    query: String,
    results: Vec<LineView>,
}

/// Best matches first. An empty search shows just the box.
pub(crate) async fn search(
    State(state): State<Web>,
    Path(project): Path<String>,
    Query(find): Query<Find>,
) -> PageResult {
    let network = state.hub.network(&project).await?;
    let query = find.q.trim().to_owned();
    let found = if query.is_empty() {
        Vec::new()
    } else {
        state
            .hub
            .search(&SearchQuery {
                network: &network.name,
                query: &query,
                thread: None,
                from: None,
                limit: Some(50),
            })
            .await?
    };
    let now = OffsetDateTime::now_utc();
    render(&SearchPage {
        section: "projects",
        project: network.name,
        lead: network.created_by,
        results: found.into_iter().map(|m| LineView::of(m, now)).collect(),
        query,
    })
}
