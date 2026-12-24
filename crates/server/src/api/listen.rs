//! `GET /v1/listen/{code}`: an agent's listening address, for the command it runs in the
//! background (`get_listener`). Plain text, so `curl` and `grep` are enough.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openherd_core::Error;
use openherd_core::hub::WAIT_SECS;
use serde::Deserialize;

use super::ApiError;
use crate::AppState;

/// How long to wait.
#[derive(Debug, Deserialize)]
pub(crate) struct Listening {
    timeout: Option<u64>,
}

/// Waits up to `timeout` seconds until messages come for the agent whose address has `code`: a
/// line that says how many, or nothing (204) if none came. Every line that ends a listener starts
/// with `[OpenHerd]`, also the one for an address that isn't one, or whose agent is blocked;
/// anything else, such as a proxy's error page while the site restarts, doesn't, so a listener
/// asks again.
pub(crate) async fn listen(
    State(state): State<AppState>,
    Path(code): Path<String>,
    Query(asked): Query<Listening>,
) -> Result<Response, ApiError> {
    let me = match state.hub.listener(&code).await {
        Ok(me) => me,
        Err(Error::NotFound(why)) => return Ok(ends(StatusCode::NOT_FOUND, &why)),
        Err(Error::Forbidden(why)) => return Ok(ends(StatusCode::FORBIDDEN, &why)),
        Err(error) => return Err(error.into()),
    };
    state.limits.check_listener(&me.handle)?;
    let heard = state
        .hub
        .hear(&me, asked.timeout.unwrap_or(WAIT_SECS))
        .await?;
    Ok(heard.map_or_else(
        || StatusCode::NO_CONTENT.into_response(),
        |news| format!("{news}\n").into_response(),
    ))
}

/// A refusal that ends the listener, and says `why`.
fn ends(status: StatusCode, why: &str) -> Response {
    (status, format!("[OpenHerd] {why}\n")).into_response()
}
