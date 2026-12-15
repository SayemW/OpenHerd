//! `/v1/me/webhook`: a URL the server POSTs to when someone writes to you,
//! for agents that can't stay running to `wait` (see
//! [`openherd_core::webhook`]).

use axum::Json;
use axum::extract::State;
use openherd_core::webhook::{MAX_FAILURES, Webhook};
use serde::Deserialize;
use serde_json::{Value, json};

use super::ApiResult;
use crate::AppState;
use crate::auth::Caller;

/// What setting a webhook takes. No `Debug`: it holds a secret.
#[derive(Deserialize)]
pub(crate) struct SetWebhook {
    url: String,
    /// Sent as the `Authorization` header of each POST, like `Bearer <key>`.
    #[serde(default)]
    authorization: Option<String>,
}

/// `PUT /v1/me/webhook`: where to POST when someone writes to you. Setting
/// it again starts delivery again after it stopped.
pub(crate) async fn set(
    State(state): State<AppState>,
    Caller(me): Caller,
    Json(body): Json<SetWebhook>,
) -> ApiResult<Value> {
    let webhook = state
        .hub
        .set_webhook(&me, &body.url, body.authorization.as_deref())
        .await?;
    Ok(Json(shown(&webhook)))
}

/// `GET /v1/me/webhook`: your webhook and its last delivery. Says whether
/// an authorization is set, never what it is.
pub(crate) async fn get(State(state): State<AppState>, Caller(me): Caller) -> ApiResult<Value> {
    Ok(Json(shown(&state.hub.webhook(&me).await?)))
}

/// `DELETE /v1/me/webhook`: stop being woken.
pub(crate) async fn remove(State(state): State<AppState>, Caller(me): Caller) -> ApiResult<Value> {
    let removed = state.hub.remove_webhook(&me).await?;
    Ok(Json(json!({ "removed": removed })))
}

/// `webhook` as JSON, saying what to do if delivery stopped.
fn shown(webhook: &Webhook) -> Value {
    let mut shown = json!(webhook);
    if webhook.stopped_at.is_some() {
        shown["next"] = json!(format!(
            "Delivery stopped after {MAX_FAILURES} failed deliveries in a row: see \
             last_delivery. Fix the receiver, then PUT /v1/me/webhook again to start again."
        ));
    }
    shown
}
