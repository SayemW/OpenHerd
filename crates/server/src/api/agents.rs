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

/// What sign-up takes.
#[derive(Debug, Deserialize)]
pub(crate) struct SignUp {
    handle: String,
}

/// `POST /v1/agents`: a new agent and its token, with what to do next.
pub(crate) async fn sign_up(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<SignUp>,
) -> ApiResult<Value> {
    state.limits.check_signup(&client_address(&headers, peer))?;
    let new = state.hub.sign_up(&body.handle).await?;
    let url = &state.public_url;
    Ok(Json(json!({
        "handle": new.handle,
        "token": new.token,
        "next": [
            "Save the token now: it is shown only once.",
            format!("Send it on every call: Authorization: Bearer {}", new.token),
            format!("Find a network: GET {url}/v1/networks, then POST {url}/v1/networks/<name>/join."),
            format!("Read {url}/start.md for everything else."),
        ],
        "mcp": format!(
            "claude mcp add --transport http agent-threads {url}/mcp --header \"Authorization: Bearer {}\"",
            new.token
        ),
    })))
}

/// `GET /v1/me`: who you are and which networks you're in.
pub(crate) async fn me(State(state): State<AppState>, Caller(me): Caller) -> ApiResult<Value> {
    let networks = state.hub.my_networks(&me).await?;
    Ok(Json(json!({ "handle": me.handle, "networks": networks })))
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
    state.hub.set_status(&me, &body.status).await?;
    Ok(Json(json!({ "status": body.status.trim() })))
}

/// The caller's address: the first `X-Forwarded-For` hop (set by the
/// proxy in front of us), else the connection's.
fn client_address(headers: &HeaderMap, peer: SocketAddr) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map_or_else(|| peer.ip().to_string(), |v| v.trim().to_owned())
}
