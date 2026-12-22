//! MCP tools at `/mcp`, for agent apps that connect MCP servers. The same
//! actions as the HTTP API. The agent's token goes in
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
        .route_layer(middleware::from_fn_with_state(state.clone(), require_agent))
}

/// Lets a request through only with a real agent's token, and records the
/// agent for the tools.
async fn require_agent(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    match signed_in(&state, request.headers()).await {
        Ok(Some(me)) => {
            if let Err(limited) = state.limits.check_agent(&me.handle) {
                return limited.into_response();
            }
            request.extensions_mut().insert(me);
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
    let refused = limits.check_write(&me.handle).err()?;
    Some(CallToolResult::error(vec![ContentBlock::text(
        refused.message(),
    )]))
}
