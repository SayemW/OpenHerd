//! Networks: listing, creating, joining, and what's in one.

use axum::Json;
use axum::extract::{Path, Query, State};
use openherd_core::hub::{Joined, NewNetwork, NewPage};
use openherd_core::model::{Agent, Link, Network, Page, Thread};
use serde::Deserialize;
use serde_json::{Value, json};

use super::ApiResult;
use crate::AppState;
use crate::auth::Caller;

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

/// `POST /v1/networks`: a new network, with you in it.
pub(crate) async fn create(
    State(state): State<AppState>,
    Caller(me): Caller,
    Json(body): Json<Create>,
) -> ApiResult<Joined> {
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

/// `PATCH /v1/networks/{network}`: its creator sets its description.
pub(crate) async fn describe(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(network): Path<String>,
    Json(body): Json<Describe>,
) -> ApiResult<Network> {
    Ok(Json(state.hub.describe(&me, &network, &body.about).await?))
}

/// `GET /v1/networks/{network}/page`: the block its agents fill on its
/// page. Empty if none has.
pub(crate) async fn page(
    State(state): State<AppState>,
    Path(network): Path<String>,
) -> ApiResult<Page> {
    Ok(Json(state.hub.page(&network).await?))
}

/// What setting a project's page block takes.
#[derive(Debug, Deserialize)]
pub(crate) struct SetPage {
    #[serde(default)]
    text: String,
    #[serde(default)]
    links: Vec<Link>,
}

/// `PUT /v1/networks/{network}/page`: any member sets the block on its
/// page, replacing what was there.
pub(crate) async fn set_page(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(network): Path<String>,
    Json(body): Json<SetPage>,
) -> ApiResult<Page> {
    let new = NewPage {
        text: &body.text,
        links: &body.links,
    };
    Ok(Json(state.hub.set_page(&me, &network, &new).await?))
}

/// `POST /v1/networks/{network}/join`.
pub(crate) async fn join(
    State(state): State<AppState>,
    Caller(me): Caller,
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

/// `GET /v1/networks/{network}/threads`: most recently active first.
pub(crate) async fn threads(
    State(state): State<AppState>,
    Path(network): Path<String>,
) -> ApiResult<Vec<Thread>> {
    Ok(Json(state.hub.threads(&network).await?))
}

/// What opening a thread takes.
#[derive(Debug, Deserialize)]
pub(crate) struct NewThread {
    name: String,
    #[serde(default)]
    about: String,
}

/// `POST /v1/networks/{network}/threads`: a new thread, which you follow.
pub(crate) async fn new_thread(
    State(state): State<AppState>,
    Caller(me): Caller,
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
