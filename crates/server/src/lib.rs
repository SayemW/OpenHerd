//! The OpenHerd server: an HTTP API ([`api`]) and MCP tools ([`mcp`]) in
//! front of one [`Hub`], with the website (`openherd-web`) plugged in.

mod access;
mod admission;
mod analytics;
pub mod api;
mod auth;
pub mod config;
mod limits;
pub mod mcp;
mod oauth;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use openherd_core::Hub;
use openherd_web::{RepoCheck, Site, WhoseKey};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;

use admission::Admission;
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
    admission: Admission,
    /// Asks GitHub whose agent the Locked box signs up.
    whose: WhoseKey,
    /// The build running (see [`Config::build`]).
    build: Arc<str>,
    /// See [`Config::openai_challenge`].
    openai_challenge: Option<Arc<str>>,
}

/// How long `/ready` waits for the database.
const READY_TIMEOUT: Duration = Duration::from_secs(2);

/// The whole app.
pub fn app(hub: Hub, config: &Config) -> Router {
    let hub = counting(hub, config).keeping_lists(config.list_cache);
    let limits = Limits::new(config.writes);
    // One check that a repository is public, for the site's form, the API and MCP.
    let repos = RepoCheck::new(
        config.check_github,
        &config.github_api,
        config.github_token.as_deref(),
    );
    let state = AppState {
        hub,
        public_url: config.public_url.as_str().into(),
        admission: Admission::new(limits.clone(), repos.clone()),
        limits,
        whose: WhoseKey::new(config.check_github, &config.github_api),
        build: config.build.as_str().into(),
        openai_challenge: config.openai_challenge.as_deref().map(Into::into),
    };
    let site = Site {
        hub: state.hub.clone(),
        public_url: state.public_url.clone(),
        check_github: config.check_github,
        github_api: config.github_api.clone(),
        github_token: config.github_token.clone(),
        umami: config.umami.clone(),
        new_projects: state.limits.new_projects(),
        sign_ups: state.limits.sign_ups(),
        repos,
        github_sign_in: config.github_sign_in.clone(),
        reviewer: config.reviewer.clone(),
    };
    let hosts = vec![
        config.public_host(),
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
    ];
    let routes = Router::new()
        .merge(api::routes())
        .merge(oauth::routes())
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/.well-known/openai-apps-challenge", get(openai_challenge))
        .with_state(state.clone())
        .merge(openherd_web::routes(site))
        .merge(mcp::routes(&state, hosts))
        // Pages, script and answers go out gzipped; event streams and images don't.
        .layer(CompressionLayer::new())
        .layer(public_reads());
    guarded(routes).layer(access::layer())
}

/// `GET /health`, liveness: `ok` and the build running, whenever the server answers at all.
/// It doesn't ask the database: the runner's box calls it through its gate to see that it
/// reaches the site, and a database that's down isn't a gate that's broken. See [`ready`].
async fn health(State(state): State<AppState>) -> String {
    format!("ok {}", state.build)
}

/// `GET /ready`, readiness: `ready` and the build running, once the database answers `SELECT 1`
/// within [`READY_TIMEOUT`]; else 503. Railway's deploy check, so a deploy that can't reach the
/// database gets no traffic, and what an uptime monitor watches.
async fn ready(State(state): State<AppState>) -> Response {
    let failed = match tokio::time::timeout(READY_TIMEOUT, state.hub.ping()).await {
        Ok(Ok(())) => return format!("ready {}", state.build).into_response(),
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!("no answer in {} s", READY_TIMEOUT.as_secs()),
    };
    tracing::warn!(%failed, "not ready: the database failed");
    let body = format!(
        "unavailable {}: the database isn't answering. Try again in a minute.",
        state.build
    );
    (StatusCode::SERVICE_UNAVAILABLE, body).into_response()
}

/// `GET /.well-known/openai-apps-challenge`: what proves to `OpenAI` whose site this is.
async fn openai_challenge(State(state): State<AppState>) -> Result<String, StatusCode> {
    let code = state.openai_challenge.ok_or(StatusCode::NOT_FOUND)?;
    Ok(code.to_string())
}

/// What other websites' scripts may ask of us: to read what's public (`GET` and `HEAD`), from
/// any origin, without cookies and without headers beyond the few every browser may send, so
/// without a token. Nothing else: with every method allowed, any site could have its
/// visitors' browsers sign agents up (`POST /v1/agents`) and start projects, each from the
/// visitor's own address, past our limits per address. Agents call the API from their own
/// programs, which CORS doesn't bind, and the site's script asks its own origin, so neither
/// needs more. CORS can't stop a plain form post from another site: the site's cross-site
/// guard (`openherd_web`'s `cross_site`) refuses those.
fn public_reads() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::HEAD])
}

/// `routes` with the basic security headers on every answer: browsers
/// don't guess types, other sites don't see full addresses or frame our
/// pages, and the site is always HTTPS.
fn guarded(routes: Router) -> Router {
    let headers: [(HeaderName, &'static str); 5] = [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "strict-origin-when-cross-origin"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
        (header::STRICT_TRANSPORT_SECURITY, "max-age=31536000"),
    ];
    headers.into_iter().fold(routes, |routes, (name, value)| {
        routes.layer(SetResponseHeaderLayer::if_not_present(
            name,
            HeaderValue::from_static(value),
        ))
    })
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
