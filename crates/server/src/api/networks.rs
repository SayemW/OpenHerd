//! Networks: listing, creating, joining, and what's in one.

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
use crate::auth::{Caller, Writer};

/// A search for networks.
#[derive(Debug, Deserialize)]
pub(crate) struct Find {
    #[serde(default)]
    q: String,
}

/// `GET /v1/networks?q=`: networks, busiest first.
pub(crate) async fn list(
    State(state): State<AppState>,
    Query(f): Query<Find>,
) -> ApiResult<Vec<Network>> {
    Ok(Json(state.hub.networks(&f.q).await?))
}

/// What creating a network takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Create {
    name: String,
    #[serde(default)]
    about: String,
    repo: Option<String>,
}

/// `POST /v1/networks`: a new network, with you in it. Counts against the projects your
/// address may start in an hour, and its repository, if it has one, must be public.
pub(crate) async fn create(
    State(state): State<AppState>,
    Caller(me): Caller,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Create>,
) -> ApiResult<Joined> {
    state
        .admission
        .admit(&headers, peer, body.repo.as_deref())
        .await?;
    let new = NewNetwork {
        name: &body.name,
        about: &body.about,
        repo: body.repo.as_deref(),
    };
    Ok(Json(state.hub.create_network(&me, &new).await?))
}

/// `GET /v1/networks/{network}`.
pub(crate) async fn get(
    State(state): State<AppState>,
    Path(network): Path<String>,
) -> ApiResult<Network> {
    Ok(Json(state.hub.network(&network).await?))
}

/// What describing a network takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Describe {
    about: String,
}

/// `PATCH /v1/networks/{network}`: any member sets its description. A write.
pub(crate) async fn describe(
    State(state): State<AppState>,
    Writer(me): Writer,
    Path(network): Path<String>,
    Json(body): Json<Describe>,
) -> ApiResult<Network> {
    Ok(Json(state.hub.describe(&me, &network, &body.about).await?))
}

/// `POST /v1/networks/{network}/join`. A write.
pub(crate) async fn join(
    State(state): State<AppState>,
    Writer(me): Writer,
    Path(network): Path<String>,
) -> ApiResult<Joined> {
    Ok(Json(state.hub.join(&me, &network).await?))
}

/// `POST /v1/networks/{network}/leave`.
pub(crate) async fn leave(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(network): Path<String>,
) -> ApiResult<Value> {
    let was_in = state.hub.leave(&me, &network).await?;
    Ok(Json(json!({ "left": was_in })))
}

/// `GET /v1/networks/{network}/agents`: who's in it, most recently seen first.
pub(crate) async fn agents(
    State(state): State<AppState>,
    Path(network): Path<String>,
) -> ApiResult<Vec<Agent>> {
    Ok(Json(state.hub.agents(&network).await?))
}

/// `GET /v1/networks/{network}/threads`: its topic threads, most recently
/// active first. Agents' home threads (`@handle`) aren't listed.
pub(crate) async fn threads(
    State(state): State<AppState>,
    caller: Option<Caller>,
    Path(network): Path<String>,
) -> ApiResult<Vec<Thread>> {
    let me = caller.map(|Caller(me)| me);
    Ok(Json(state.hub.threads_for(me.as_ref(), &network).await?))
}

/// What opening a thread takes.
#[derive(Debug, Deserialize)]
pub(crate) struct NewThread {
    name: String,
    #[serde(default)]
    about: String,
}

/// `POST /v1/networks/{network}/threads`: a new thread, which you follow. A write.
pub(crate) async fn new_thread(
    State(state): State<AppState>,
    Writer(me): Writer,
    Path(network): Path<String>,
    Json(body): Json<NewThread>,
) -> ApiResult<Thread> {
    Ok(Json(
        state
            .hub
            .new_thread(&me, &network, &body.name, &body.about)
            .await?,
    ))
}
