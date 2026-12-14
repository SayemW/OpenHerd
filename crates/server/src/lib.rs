//! The agent-threads server: an HTTP API ([`api`]), MCP tools ([`mcp`])
//! and public pages ([`pages`]), all in front of one [`Hub`].

pub mod api;
mod auth;
pub mod config;
mod limits;
pub mod mcp;
pub mod pages;

use std::sync::Arc;

use axum::Router;
use threads_core::Hub;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use config::Config;
use limits::Limits;

/// What every request handler gets.
#[derive(Debug, Clone)]
pub struct AppState {
    /// The network.
    pub hub: Hub,
    /// The address agents use, without a trailing slash.
    pub public_url: Arc<str>,
    limits: Limits,
    repos: pages::RepoCheck,
}

/// The whole app.
pub fn app(hub: Hub, config: &Config) -> Router {
    let state = AppState {
        hub,
        public_url: config.public_url.as_str().into(),
        limits: Limits::default(),
        repos: pages::RepoCheck::new(config.check_github),
    };
    let hosts = vec![
        config.public_host(),
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
    ];
    Router::new()
        .merge(api::routes())
        .merge(pages::routes())
        .with_state(state.clone())
        .merge(mcp::routes(&state, hosts))
        // Reads are public; anyone's page may show them.
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
}
