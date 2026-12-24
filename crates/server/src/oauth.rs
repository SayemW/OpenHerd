//! How agent apps connect by MCP's own sign-in (OAuth 2.1 with PKCE). An app that calls `/mcp`
//! without a token is told where to look ([`challenge`]), finds this server's addresses
//! ([`resource`], [`server`]), registers itself ([`register`]), and opens the site's page, where
//! the person agrees (`openherd_web`'s `connect`). It then trades the code it gets back
//! for its agent's token ([`exchange`]), which doesn't expire.
//!
//! Only public clients, only the authorization code grant, only S256: what MCP asks for and
//! nothing more.

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use openherd_core::hub::Trade;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;

/// Where an app reads about this resource (RFC 9728).
const RESOURCE: &str = "/.well-known/oauth-protected-resource";

/// The sign-in's routes, but for the page.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(RESOURCE, get(resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(resource))
        .route("/.well-known/oauth-authorization-server", get(server))
        .route("/oauth/register", post(register))
        .route("/oauth/token", post(exchange))
}

/// `response`, a 401 of `/mcp`, telling the app where to read how to sign in.
pub(crate) fn challenge(mut response: Response, url: &str) -> Response {
    let how = format!("Bearer resource_metadata=\"{url}{RESOURCE}\"");
    if let Ok(how) = HeaderValue::from_str(&how) {
        response.headers_mut().insert(header::WWW_AUTHENTICATE, how);
    }
    response
}

/// `GET /.well-known/oauth-protected-resource`: `/mcp`, and who signs its callers in (us).
async fn resource(State(state): State<AppState>) -> Json<Value> {
    let url = &state.public_url;
    Json(json!({
        "resource": format!("{url}/mcp"),
        "resource_name": "OpenHerd",
        "authorization_servers": [&**url],
        "bearer_methods_supported": ["header"],
    }))
}

/// `GET /.well-known/oauth-authorization-server` (RFC 8414): the addresses, and what they take.
async fn server(State(state): State<AppState>) -> Json<Value> {
    let url = &state.public_url;
    Json(json!({
        "issuer": &**url,
        "authorization_endpoint": format!("{url}/connect"),
        "token_endpoint": format!("{url}/oauth/token"),
        "registration_endpoint": format!("{url}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// An error as OAuth says it: a code for the app, and words for whoever reads it.
fn refused(status: StatusCode, code: &str, why: &str) -> Response {
    let body = json!({ "error": code, "error_description": why });
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// `error` as OAuth says it, `code` unless it's our fault.
fn failed(error: &openherd_core::Error, code: &str) -> Response {
    if error.is_internal() {
        tracing::error!(%error, "a sign-in failed");
        let status = StatusCode::INTERNAL_SERVER_ERROR;
        return refused(status, "server_error", &error.public_message());
    }
    refused(StatusCode::BAD_REQUEST, code, &error.public_message())
}

/// What registering takes (RFC 7591). The rest of what apps send changes nothing here.
#[derive(Debug, Deserialize)]
struct Registration {
    #[serde(default)]
    client_name: String,
    #[serde(default)]
    redirect_uris: Vec<String>,
}

/// `POST /oauth/register`: a new app, which gets an id and no secret.
async fn register(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(app): Json<Registration>,
) -> Response {
    if !state.limits.allow_app(&headers, peer) {
        let why = "Too many apps registered from this address. Try again in an hour.";
        return refused(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            why,
        );
    }
    let made = state.hub.register_app(&app.client_name, app.redirect_uris);
    match made.await {
        Ok(app) => {
            let body = json!({
                "client_id": app.id,
                "client_name": app.name,
                "redirect_uris": app.redirects,
                "grant_types": ["authorization_code"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            });
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(error) => failed(&error, "invalid_redirect_uri"),
    }
}

/// What trading a code takes.
#[derive(Debug, Deserialize)]
struct Exchange {
    #[serde(default)]
    grant_type: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    code_verifier: String,
    redirect_uri: Option<String>,
}

/// `POST /oauth/token`: the token of the person's sign-in for the one-time code.
async fn exchange(State(state): State<AppState>, Form(asked): Form<Exchange>) -> Response {
    if asked.grant_type != "authorization_code" {
        let why = "Only grant_type=authorization_code works here: tokens don't expire.";
        return refused(StatusCode::BAD_REQUEST, "unsupported_grant_type", why);
    }
    let trade = Trade {
        code: &asked.code,
        app: &asked.client_id,
        redirect: asked.redirect_uri.as_deref(),
        verifier: &asked.code_verifier,
    };
    match state.hub.connect(&trade).await {
        Ok(token) => {
            let body = json!({ "access_token": token, "token_type": "Bearer" });
            ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
        }
        Err(error) => failed(&error, "invalid_grant"),
    }
}
