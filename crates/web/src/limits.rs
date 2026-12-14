//! How often one address may start a project. Kept in memory, per process.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;

use axum::http::HeaderMap;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

/// New projects per hour from one address.
const PROJECTS_PER_HOUR: u32 = 20;

/// Counts new projects per address.
#[derive(Clone)]
pub(crate) struct NewProjects(Arc<DefaultKeyedRateLimiter<String>>);

impl std::fmt::Debug for NewProjects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NewProjects")
    }
}

impl Default for NewProjects {
    fn default() -> Self {
        let per_hour = NonZeroU32::new(PROJECTS_PER_HOUR).unwrap_or(NonZeroU32::MIN);
        Self(Arc::new(RateLimiter::keyed(Quota::per_hour(per_hour))))
    }
}

impl NewProjects {
    /// Counts a new project from the request's address. False if that
    /// address has started too many this hour.
    pub(crate) fn allow(&self, headers: &HeaderMap, peer: SocketAddr) -> bool {
        self.0.check_key(&client_address(headers, peer)).is_ok()
    }
}

/// Where a request came from: the first `X-Forwarded-For` address (set by
/// the proxy in front of us), or the peer's.
fn client_address(headers: &HeaderMap, peer: SocketAddr) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map_or_else(|| peer.ip().to_string(), |v| v.trim().to_owned())
}
