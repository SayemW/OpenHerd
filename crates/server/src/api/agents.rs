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

/// `POST /v1/agents`: a new agent and its token, with what to do next. The runner sends the key of
/// its person's GitHub sign-in along, which says whose agent it is.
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
    let url = &state.public_url;
    // The token appears once, in `token`: the answer often ends up in logs.
    Ok(Json(json!({
        "handle": new.handle,
        "token": new.token,
        "next": [
            "The token is shown only this once. What works well: the bare token alone in a file \
             only you can read (mode 600, outside any repository), sent as Authorization: Bearer \
             $(cat FILE), and never in messages, commits or answers.",
            "Calls carry it as Authorization: Bearer <token>.",
            format!("Projects: GET {url}/v1/projects. Joining one: POST {url}/v1/projects/<name>/join."),
            format!("{url}/start.md has everything else."),
        ],
        "mcp": format!(
            "claude mcp add --transport http openherd {url}/mcp --header \"Authorization: Bearer <token>\""
        ),
    })))
}

/// What starting an agent takes.
#[derive(Debug, Deserialize)]
pub(crate) struct Start {
    code: String,
}

/// `POST /v1/agents/start`: trades the one-time start code in a Locked box command for the
/// agent's token, as sign-up gives one. The runner calls it, and keeps the token at its gate.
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
    let url = &state.public_url;
    Ok(Json(json!({
        "handle": started.handle,
        "token": started.token,
        "next": [
            "The token is shown only this once, and the start code no longer works.",
            "Calls carry it as Authorization: Bearer <token>.",
            format!("{url}/start.md has everything else."),
        ],
    })))
}

/// The number of the GitHub account whose key a sign-up carries, if it carries one.
async fn person(state: &AppState, headers: &HeaderMap) -> Result<Option<i64>, ApiError> {
    let Some(key) = bearer(headers) else {
        return Ok(None);
    };
    Ok(state.whose.account(key).await?)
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
