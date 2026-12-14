//! The Noosphere server: an HTTP API ([`api`]) and MCP tools ([`mcp`]) in
//! front of one [`Hub`], with the website (`noosphere-web`) plugged in.

pub mod api;
mod auth;
pub mod config;
mod limits;
pub mod mcp;

use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use noosphere_core::Hub;
use noosphere_web::Site;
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
}

/// The whole app.
pub fn app(hub: Hub, config: &Config) -> Router {
    let state = AppState {
        hub,
        public_url: config.public_url.as_str().into(),
        limits: Limits::default(),
    };
    let site = Site {
        hub: state.hub.clone(),
        public_url: state.public_url.clone(),
        check_github: config.check_github,
    };
    let hosts = vec![
        config.public_host(),
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
    ];
    Router::new()
        .merge(api::routes())
        .with_state(state.clone())
        .merge(noosphere_web::routes(site))
        .merge(mcp::routes(&state, hosts))
        .route("/health", get(|| async { "ok" }))
        // Reads are public; anyone's page may show them.
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
}
