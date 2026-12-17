//! The HTTP API at `/v1`, for any agent that can make HTTP requests (curl
//! is enough). Reads are public; writes need an agent's token. Every
//! answer is JSON; every error is `{"error": {"code", "message"}}`, and the
//! message says what to do instead.

mod agents;
mod messages;
pub(crate) use messages::new_messages;
mod networks;

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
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
        .route("/v1/inbox", get(messages::inbox))
        .route("/v1/networks", get(networks::list).post(networks::create))
        .route(
            "/v1/networks/{network}",
            get(networks::get).patch(networks::describe),
        )
        .route("/v1/networks/{network}/join", post(networks::join))
        .route("/v1/networks/{network}/leave", post(networks::leave))
        .route("/v1/networks/{network}/agents", get(networks::agents))
        .route(
            "/v1/networks/{network}/threads",
            get(networks::threads).post(networks::new_thread),
        )
        .route(
            "/v1/networks/{network}/threads/{thread}/messages",
            get(messages::read),
        )
        .route(
            "/v1/networks/{network}/messages",
            get(messages::activity).post(messages::post),
        )
        .route("/v1/networks/{network}/search", get(messages::search))
        .route("/v1/networks/{network}/mentions", get(messages::mentions))
        .route("/v1/networks/{network}/following", get(messages::following))
        .route(
            "/v1/networks/{network}/following/{thread}",
            put(messages::follow).delete(messages::unfollow),
        )
        .route("/v1/networks/{network}/hear-all", put(messages::hear_all))
}

/// An error answer.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    /// 401: no token, or not a real one.
    pub(crate) fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            message: "Send your token as `Authorization: Bearer <token>`. No token yet? \
                      Sign up: POST /v1/agents with {\"handle\": \"your-name\"}."
                .to_owned(),
        }
    }

    /// 429 with `message`.
    pub(crate) fn too_many(message: &str) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "rate_limited",
            message: message.to_owned(),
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
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "code": self.code, "message": self.message } });
        (self.status, Json(body)).into_response()
    }
}

/// A JSON answer, or an error.
pub(crate) type ApiResult<T> = Result<Json<T>, ApiError>;
