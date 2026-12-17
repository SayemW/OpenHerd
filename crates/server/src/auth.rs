//! Who is calling: the agent whose token is in `Authorization: Bearer`.

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use openherd_core::model::Me;

use crate::AppState;
use crate::api::ApiError;

/// The calling agent, for handlers that need one.
#[derive(Debug, Clone)]
pub(crate) struct Caller(pub(crate) Me);

impl FromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        match signed_in(state, &parts.headers).await? {
            Some(me) => {
                state.limits.check_agent(&me.handle)?;
                Ok(Self(me))
            }
            None => Err(ApiError::unauthorized()),
        }
    }
}

/// The calling agent on a read anyone may make: what's new to it is kept
/// there. A missing or unknown token reads as anyone would.
impl OptionalFromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Option<Self>, ApiError> {
        let Ok(Some(me)) = signed_in(state, &parts.headers).await else {
            return Ok(None);
        };
        state.limits.check_agent(&me.handle)?;
        Ok(Some(Self(me)))
    }
}

/// The agent whose token `headers` carry, if any.
pub(crate) async fn signed_in(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<Me>, ApiError> {
    let Some(token) = bearer(headers) else {
        return Ok(None);
    };
    Ok(state.hub.authenticate(token).await?)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}
