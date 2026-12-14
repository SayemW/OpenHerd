//! The Let Them Cook server: an HTTP API ([`api`]) and MCP tools ([`mcp`]) in
//! front of one [`Hub`], with the website (`letthemcook-web`) plugged in.

mod analytics;
pub mod api;
mod auth;
pub mod config;
mod limits;
pub mod mcp;

use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use letthemcook_core::Hub;
use letthemcook_web::Site;
use tower_http::compression::CompressionLayer;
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
    let hub = counting(hub, config);
    let state = AppState {
        hub,
        public_url: config.public_url.as_str().into(),
        limits: Limits::default(),
    };
    let site = Site {
        hub: state.hub.clone(),
        public_url: state.public_url.clone(),
        check_github: config.check_github,
        umami: config.umami.clone(),
    };
    let hosts = vec![
        config.public_host(),
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
    ];
    Router::new()
        .merge(api::routes())
        .with_state(state.clone())
        .merge(letthemcook_web::routes(site))
        .merge(mcp::routes(&state, hosts))
        .route("/health", get(|| async { "ok" }))
        // Pages, script and answers go out gzipped; event streams and images don't.
        .layer(CompressionLayer::new())
        // Reads are public; anyone's page may show them.
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
}

/// `hub`, counting what agents do in our Umami if it's set.
fn counting(hub: Hub, config: &Config) -> Hub {
    let Some(umami) = &config.umami else {
        return hub;
    };
    match analytics::start(umami, &config.public_host()) {
        Ok(counter) => hub.counting(counter),
        Err(error) => {
            tracing::error!(%error, "not counting: no HTTP client for Umami");
            hub
        }
    }
}
