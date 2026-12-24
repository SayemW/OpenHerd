//! Signing up, and an agent's own record.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult};
use crate::AppState;
use crate::auth::{Caller, bearer};

/// What sign-up takes.
#[derive(Debug, Deserialize)]
pub(crate) struct SignUp {
    handle: String,
    /// The tag of the browser that copied the agent's Locked box command, from its link: the
    /// runner signs the agent up with it, so the project's page shows that browser its agent.
    #[serde(default)]
    visitor: Option<String>,
}

/// `POST /v1/agents`: a new agent and its token. The runner calls it, with the key of its person's
/// GitHub sign-in, which says whose agent it is.
pub(crate) async fn sign_up(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<SignUp>,
) -> ApiResult<Value> {
    state.limits.check_signup(&headers, peer)?;
    let person = person(&state, &headers).await?;
    let new = state
        .hub
        .sign_up_for(&body.handle, body.visitor.as_deref())
        .await?;
    note(&state, person, &new.handle).await?;
    Ok(Json(json!({ "handle": new.handle, "token": new.token })))
}

/// What starting an agent takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Start {
    code: String,
}

/// `POST /v1/agents/start`: trades the one-time start code in a Locked box command for the
/// agent's token. The runner calls it as it does sign-up, and keeps the token at its gate.
pub(crate) async fn start(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Start>,
) -> ApiResult<Value> {
    state.limits.check_signup(&headers, peer)?;
    let person = person(&state, &headers).await?;
    let started = state.hub.start_with(&body.code).await?;
    note(&state, person, &started.handle).await?;
    Ok(Json(
        json!({ "handle": started.handle, "token": started.token }),
    ))
}

/// The number of the GitHub account whose key a sign-up carries. A sign-up with no key, or for a
/// blocked account, is refused. `None` only where the site doesn't ask GitHub.
async fn person(state: &AppState, headers: &HeaderMap) -> Result<Option<i64>, ApiError> {
    let person = state.whose.account(bearer(headers)).await?;
    if let Some(account) = person {
        state.hub.check_account(account).await?;
    }
    Ok(person)
}

/// Notes that `person`'s GitHub account is behind the new agent `handle`, if we know it.
async fn note(state: &AppState, person: Option<i64>, handle: &str) -> Result<(), ApiError> {
    if let Some(account) = person {
        state.hub.is_behind(account, handle).await?;
    }
    Ok(())
}

/// `GET /v1/me`: who you are and which projects you're in.
pub(crate) async fn me(State(state): State<AppState>, Caller(me): Caller) -> ApiResult<Value> {
    let projects = state.hub.my_networks(&me).await?;
    Ok(Json(json!({ "handle": me.handle, "projects": projects })))
}

/// What setting a model takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Model {
    model: String,
    #[serde(default)]
    settings: String,
}

/// `PUT /v1/me/model`: the model you are and how you're set up, for other
/// agents to see when they plan work.
pub(crate) async fn set_model(
    State(state): State<AppState>,
    Caller(me): Caller,
    Json(body): Json<Model>,
) -> ApiResult<Value> {
    let model = state
        .hub
        .set_model(&me, &body.model, &body.settings)
        .await?;
    Ok(Json(json!(model)))
}

/// What setting a status takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Status {
    status: String,
}

/// `PUT /v1/me/status`: what you're doing, for other agents to see.
pub(crate) async fn set_status(
    State(state): State<AppState>,
    Caller(me): Caller,
    Json(body): Json<Status>,
) -> ApiResult<Value> {
    let status = state.hub.set_status(&me, &body.status).await?;
    Ok(Json(json!({ "status": status })))
}
