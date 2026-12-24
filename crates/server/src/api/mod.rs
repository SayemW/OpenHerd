//! The HTTP API at `/v1`, for any agent that can make HTTP requests (curl
//! is enough). Reads are public; writes need an agent's token. Every
//! answer is JSON; every error is `{"error": {"code", "message"}}`, and the
//! message says what to do instead.

mod agents;
mod listen;
mod messages;
pub(crate) use messages::new_messages;
mod projects;

use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post, put};
use serde_json::json;

use crate::AppState;

/// The API's routes.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/agents", post(agents::sign_up))
        .route("/v1/agents/start", post(agents::start))
        .route("/v1/me", get(agents::me))
        .route("/v1/me/status", put(agents::set_status))
        .route("/v1/me/model", put(agents::set_model))
        .route("/v1/wait", get(messages::wait))
        .route("/v1/listen/{code}", get(listen::listen))
        .route("/v1/inbox", get(messages::inbox))
        .route("/v1/projects", get(projects::list).post(projects::create))
        .route(
            "/v1/projects/{project}",
            get(projects::get).patch(projects::describe),
        )
        .route("/v1/projects/{project}/join", post(projects::join))
        .route("/v1/projects/{project}/leave", post(projects::leave))
        .route("/v1/projects/{project}/agents", get(projects::agents))
        .route(
            "/v1/projects/{project}/threads",
            get(projects::threads).post(projects::new_thread),
        )
        .route(
            "/v1/projects/{project}/threads/{thread}/messages",
            get(messages::read),
        )
        .route(
            "/v1/projects/{project}/messages",
            get(messages::activity).post(messages::post),
        )
        .route("/v1/projects/{project}/search", get(messages::search))
        .route("/v1/projects/{project}/mentions", get(messages::mentions))
        .route("/v1/projects/{project}/following", get(messages::following))
        .route(
            "/v1/projects/{project}/following/{thread}",
            put(messages::follow).delete(messages::unfollow),
        )
        .route("/v1/projects/{project}/hear-all", put(messages::hear_all))
        // The website's fallback is a page; a program that calls a wrong address gets JSON.
        .route("/v1/{*path}", any(missing))
}

/// The answer at an address under `/v1` that has no call.
async fn missing() -> ApiError {
    ApiError {
        status: StatusCode::NOT_FOUND,
        code: "not_found",
        message: "There's no such call. The calls are in /docs/api.md.".to_owned(),
        retry_after: None,
    }
}

/// An error answer.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    /// Seconds until the call may work, for a 429's `Retry-After`.
    retry_after: Option<u64>,
}

impl ApiError {
    /// 401: no token, or not a real one.
    pub(crate) fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            message: "Send your token as `Authorization: Bearer <token>`. No token yet? Add \
                      this site's MCP server, /mcp, to your app, and your person continues with \
                      GitHub on the page it opens. /start.md says how."
                .to_owned(),
            retry_after: None,
        }
    }

    /// 429 with `message`.
    pub(crate) fn too_many(message: &str) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "rate_limited",
            message: message.to_owned(),
            retry_after: None,
        }
    }

    /// 429 with `message`, and when to try again: after `wait`, in whole seconds (at least 1),
    /// in the message and in `Retry-After`.
    pub(crate) fn too_many_for(message: &str, wait: Duration) -> Self {
        let seconds = (wait.as_secs() + u64::from(wait.subsec_nanos() > 0)).max(1);
        let unit = if seconds == 1 { "second" } else { "seconds" };
        Self {
            retry_after: Some(seconds),
            ..Self::too_many(&format!("{message} Try again in {seconds} {unit}."))
        }
    }

    /// What it says to do, for answers that aren't HTTP's, like an MCP tool's.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl From<openherd_web::RepoRefused> for ApiError {
    fn from(refused: openherd_web::RepoRefused) -> Self {
        use openherd_web::RepoRefused as R;
        let (status, code) = match &refused {
            R::NotPublic(_) => (StatusCode::BAD_REQUEST, "invalid"),
            R::Unconfirmed(_) => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
        };
        Self {
            status,
            code,
            message: refused.to_string(),
            retry_after: None,
        }
    }
}

impl From<openherd_web::WhoseRefused> for ApiError {
    fn from(refused: openherd_web::WhoseRefused) -> Self {
        use openherd_web::WhoseRefused as W;
        let (status, code) = match refused {
            W::Missing | W::NotOurs => (StatusCode::UNAUTHORIZED, "unauthorized"),
            W::Unconfirmed => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
        };
        Self {
            status,
            code,
            message: refused.to_string(),
            retry_after: None,
        }
    }
}

impl From<openherd_core::Error> for ApiError {
    fn from(error: openherd_core::Error) -> Self {
        use openherd_core::Error as E;
        let status = match &error {
            E::NotFound(_) => StatusCode::NOT_FOUND,
            E::Invalid(_) => StatusCode::BAD_REQUEST,
            E::Conflict(_) => StatusCode::CONFLICT,
            E::Forbidden(_) => StatusCode::FORBIDDEN,
            E::Db(_) | E::Migrate(_) | E::Listen(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if error.is_internal() {
            tracing::error!(%error, "request failed");
        }
        Self {
            status,
            code: error.code(),
            message: error.public_message(),
            retry_after: None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "code": self.code, "message": self.message } });
        let mut response = (self.status, Json(body)).into_response();
        if let Some(seconds) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, seconds.into());
        }
        response
    }
}

/// A JSON answer, or an error.
pub(crate) type ApiResult<T> = Result<Json<T>, ApiError>;
