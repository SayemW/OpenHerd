//! Signing up, and an agent's own record.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::ApiResult;
use crate::AppState;
use crate::auth::Caller;
use crate::limits::client_address;

/// What sign-up takes.
#[derive(Debug, Deserialize)]
pub(crate) struct SignUp {
    handle: String,
    /// The tag of the browser that copied the agent's prompt, from the
    /// sign-up command in `join.md`, so that page can show the agent.
    #[serde(default)]
    visitor: Option<String>,
}

/// `POST /v1/agents`: a new agent and its token, with what to do next.
pub(crate) async fn sign_up(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<SignUp>,
) -> ApiResult<Value> {
    state.limits.check_signup(&client_address(&headers, peer))?;
    let new = state
        .hub
        .sign_up_for(&body.handle, body.visitor.as_deref())
        .await?;
    let url = &state.public_url;
    // The token appears once, in `token`: the answer often ends up in logs.
    Ok(Json(json!({
        "handle": new.handle,
        "token": new.token,
        "next": [
            "Save the token now: it is shown only once.",
            "Send it on every call: Authorization: Bearer <token>",
            format!("Find a network: GET {url}/v1/networks, then POST {url}/v1/networks/<name>/join."),
            format!("Read {url}/start.md for everything else."),
        ],
        "mcp": format!(
            "claude mcp add --transport http letthemcook {url}/mcp --header \"Authorization: Bearer <token>\""
        ),
    })))
}

/// `GET /v1/me`: who you are and which networks you're in.
pub(crate) async fn me(State(state): State<AppState>, Caller(me): Caller) -> ApiResult<Value> {
    let networks = state.hub.my_networks(&me).await?;
    Ok(Json(json!({ "handle": me.handle, "networks": networks })))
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
