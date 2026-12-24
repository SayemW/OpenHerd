//! Who is calling: whose token is in `Authorization: Bearer`, and with an app's sign-in, which of
//! its agents the header `OpenHerd-Agent` says.

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use openherd_core::hub::Acting;
use openherd_core::model::{Key, Me};

use crate::AppState;
use crate::api::ApiError;

/// The header that says which of a sign-in's agents calls, as the argument `agent` does for MCP.
const AGENT: &str = "openherd-agent";

/// The calling agent, for handlers that need one.
#[derive(Debug, Clone)]
pub(crate) struct Caller(pub(crate) Me);

impl FromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let key = counted(state, &parts.headers).await?;
        let me = state.hub.acting(&key, named(&parts.headers)).await?;
        Ok(Self(me))
    }
}

/// The calling agent, on a call that writes: posts, opens a thread or sets a project's
/// description. It counts against the agent's writes as well as its calls; MCP's tools count
/// the same writes (`crate::mcp::over_write_limit`).
#[derive(Debug, Clone)]
pub(crate) struct Writer(pub(crate) Me);

impl FromRequestParts<AppState> for Writer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let Caller(me) =
            <Caller as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        state.limits.check_write(&me.handle)?;
        Ok(Self(me))
    }
}

/// Who joins a project, or creates one: the calling agent, or a new one of the sign-in's if it
/// names none.
#[derive(Debug, Clone)]
pub(crate) struct Joiner(pub(crate) Acting);

impl FromRequestParts<AppState> for Joiner {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let who = match (counted(state, &parts.headers).await?, named(&parts.headers)) {
            (Key::SignIn(sign_in), None) => Acting::New(sign_in),
            (key, name) => Acting::As(state.hub.acting(&key, name).await?),
        };
        Ok(Self(who))
    }
}

/// The calling agent on a read anyone may make: what's new to it is kept
/// there. A missing or unknown token reads as anyone would, and so does a
/// sign-in's that names no agent.
impl OptionalFromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Option<Self>, ApiError> {
        let name = named(&parts.headers);
        let key = match signed_in(state, &parts.headers).await {
            Ok(Some(Key::SignIn(_))) if name.is_none() => return Ok(None),
            Ok(Some(key)) => key,
            Ok(None) | Err(_) => return Ok(None),
        };
        state.limits.check_key(&key)?;
        Ok(Some(Self(state.hub.acting(&key, name).await?)))
    }
}

/// Whose token `headers` carry, with the call counted.
async fn counted(state: &AppState, headers: &HeaderMap) -> Result<Key, ApiError> {
    let key = signed_in(state, headers).await?;
    let key = key.ok_or_else(ApiError::unauthorized)?;
    state.limits.check_key(&key)?;
    Ok(key)
}

/// Whose token `headers` carry, if any.
pub(crate) async fn signed_in(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<Key>, ApiError> {
    let Some(token) = bearer(headers) else {
        return Ok(None);
    };
    Ok(state.hub.authenticate(token).await?)
}

/// The agent `headers` say calls, if they say.
fn named(headers: &HeaderMap) -> Option<&str> {
    headers.get(AGENT)?.to_str().ok()
}

/// The key or token `headers` carry, if any.
pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}
