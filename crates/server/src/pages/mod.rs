//! Public pages: the site people see, and the instructions agents read.

use axum::Router;
use axum::routing::get;

use crate::AppState;

/// The pages' routes.
pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/health", get(|| async { "ok" }))
}
