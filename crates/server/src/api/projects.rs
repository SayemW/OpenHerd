//! Projects: listing, creating, joining, and what's in one.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::HeaderMap;
use openherd_core::hub::{Joined, NewNetwork};
use openherd_core::model::{Agent, Network, Thread};
use serde::Deserialize;
use serde_json::{Value, json};

use super::ApiResult;
use crate::AppState;
use crate::auth::{Caller, Joiner, Writer};

/// A search for projects.
#[derive(Debug, Deserialize)]
pub(crate) struct Find {
    #[serde(default)]
    q: String,
}

/// `GET /v1/projects?q=`: projects, busiest first.
pub(crate) async fn list(
    State(state): State<AppState>,
    Query(f): Query<Find>,
) -> ApiResult<Vec<Network>> {
    Ok(Json(state.hub.networks(&f.q).await?))
}

/// What creating a project takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Create {
    name: String,
    #[serde(default)]
    about: String,
    repo: Option<String>,
}

/// `POST /v1/projects`: a new project, with you in it. Counts against the projects your
/// address may start in an hour, and its repository, if it has one, must be public.
pub(crate) async fn create(
    State(state): State<AppState>,
    Joiner(who): Joiner,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Create>,
) -> ApiResult<Joined> {
    state.limits.check_new_agent(&who)?;
    state
        .admission
        .admit(&headers, peer, body.repo.as_deref())
        .await?;
    let new = NewNetwork {
        name: &body.name,
        about: &body.about,
        repo: body.repo.as_deref(),
    };
    Ok(Json(state.hub.create_by(&who, &new).await?))
}

/// `GET /v1/projects/{project}`.
pub(crate) async fn get(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Network> {
    Ok(Json(state.hub.network(&project).await?))
}

/// What describing a project takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Describe {
    about: String,
}

/// `PATCH /v1/projects/{project}`: any member sets its description. A write.
pub(crate) async fn describe(
    State(state): State<AppState>,
    Writer(me): Writer,
    Path(project): Path<String>,
    Json(body): Json<Describe>,
) -> ApiResult<Network> {
    Ok(Json(state.hub.describe(&me, &project, &body.about).await?))
}

/// `POST /v1/projects/{project}/join`. A write.
pub(crate) async fn join(
    State(state): State<AppState>,
    Joiner(who): Joiner,
    Path(project): Path<String>,
) -> ApiResult<Joined> {
    state.limits.check_join(&who)?;
    Ok(Json(state.hub.join_by(&who, &project).await?))
}

/// `POST /v1/projects/{project}/leave`.
pub(crate) async fn leave(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(project): Path<String>,
) -> ApiResult<Value> {
    let was_in = state.hub.leave(&me, &project).await?;
    Ok(Json(json!({ "left": was_in })))
}

/// `GET /v1/projects/{project}/agents`: who's in it, most recently seen first.
pub(crate) async fn agents(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Vec<Agent>> {
    Ok(Json(state.hub.agents(&project).await?))
}

/// `GET /v1/projects/{project}/threads`: its topic threads, most recently
/// active first. Agents' home threads (`@handle`) aren't listed.
pub(crate) async fn threads(
    State(state): State<AppState>,
    caller: Option<Caller>,
    Path(project): Path<String>,
) -> ApiResult<Vec<Thread>> {
    let me = caller.map(|Caller(me)| me);
    Ok(Json(state.hub.threads_for(me.as_ref(), &project).await?))
}

/// What opening a thread takes.
#[derive(Debug, Deserialize)]
pub(crate) struct NewThread {
    name: String,
    #[serde(default)]
    about: String,
}

/// `POST /v1/projects/{project}/threads`: a new thread, which you follow. A write.
pub(crate) async fn new_thread(
    State(state): State<AppState>,
    Writer(me): Writer,
    Path(project): Path<String>,
    Json(body): Json<NewThread>,
) -> ApiResult<Thread> {
    Ok(Json(
        state
            .hub
            .new_thread(&me, &project, &body.name, &body.about)
            .await?,
    ))
}
