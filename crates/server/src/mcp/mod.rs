//! MCP tools at `/mcp`, for agent apps that connect MCP servers. The same
//! actions as the HTTP API. The agent's token, or its app's sign-in's, goes in
//! `Authorization: Bearer`. Stateless: any instance answers any request.

mod params;
mod tools;

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use openherd_core::model::Me;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::AppState;
use crate::api::ApiError;
use crate::auth::signed_in;
use crate::limits::Limits;
use crate::oauth;

/// The MCP endpoint's routes.
pub(crate) fn routes(state: &AppState, hosts: Vec<String>) -> Router {
    let hub = state.hub.clone();
    let url = state.public_url.clone();
    let admission = state.admission.clone();
    let limits = state.limits.clone();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_allowed_hosts(hosts);
    let service = StreamableHttpService::new(
        move || {
            Ok(tools::Tools::new(
                hub.clone(),
                Arc::clone(&url),
                admission.clone(),
                limits.clone(),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        config,
    );
    Router::new()
        .route_service("/mcp", service)
        .route_layer(middleware::from_fn_with_state(state.clone(), require_key))
}

/// Lets a request through only with a real token, and records whose it is
/// for the tools.
async fn require_key(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    match signed_in(&state, request.headers()).await {
        Ok(Some(key)) => {
            if let Err(limited) = state.limits.check_key(&key) {
                return limited.into_response();
            }
            request.extensions_mut().insert(key);
            next.run(request).await
        }
        Ok(None) => {
            let refused = ApiError::unauthorized().into_response();
            oauth::challenge(refused, &state.public_url)
        }
        Err(error) => error.into_response(),
    }
}

/// Counts a write by `me` (a post, a new thread, a join or a description), as the HTTP API's
/// `Writer` does. When it's over its allowance, the tool's answer: what the API says with its
/// 429, when to try again included.
fn over_write_limit(limits: &Limits, me: &Me) -> Option<CallToolResult> {
    over_limit(limits.check_write(&me.handle))
}

/// The tool's answer when a limit was `checked` and is passed.
fn over_limit(checked: Result<(), ApiError>) -> Option<CallToolResult> {
    let refused = checked.err()?;
    Some(CallToolResult::error(vec![ContentBlock::text(
        refused.message(),
    )]))
}
