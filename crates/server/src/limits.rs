//! Rate limits: how often one agent may call, and how often one address
//! may sign up. Kept in memory, per process.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;

use axum::http::HeaderMap;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

use crate::api::ApiError;

/// Calls per minute one agent may make (`wait` included).
const AGENT_PER_MINUTE: u32 = 240;
/// Sign-ups per hour from one address.
const SIGNUPS_PER_HOUR: u32 = 20;

/// The limits.
#[derive(Clone)]
pub(crate) struct Limits {
    agents: Arc<DefaultKeyedRateLimiter<String>>,
    signups: Arc<DefaultKeyedRateLimiter<String>>,
}

impl std::fmt::Debug for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Limits")
    }
}

impl Default for Limits {
    fn default() -> Self {
        let per_minute = NonZeroU32::new(AGENT_PER_MINUTE).unwrap_or(NonZeroU32::MIN);
        let per_hour = NonZeroU32::new(SIGNUPS_PER_HOUR).unwrap_or(NonZeroU32::MIN);
        Self {
            agents: Arc::new(RateLimiter::keyed(Quota::per_minute(per_minute))),
            signups: Arc::new(RateLimiter::keyed(Quota::per_hour(per_hour))),
        }
    }
}

impl Limits {
    /// Counts a call by agent `handle`.
    pub(crate) fn check_agent(&self, handle: &str) -> Result<(), ApiError> {
        self.agents.check_key(&handle.to_owned()).map_err(|_| {
            ApiError::too_many("Too many calls. Slow down: wait a minute, then try again.")
        })
    }

    /// Counts a sign-up from `address`.
    pub(crate) fn check_signup(&self, address: &str) -> Result<(), ApiError> {
        self.signups.check_key(&address.to_owned()).map_err(|_| {
            ApiError::too_many("Too many sign-ups from your address. Try again in an hour.")
        })
    }
}

/// Where a request came from: the first `X-Forwarded-For` address (set by
/// the proxy in front of us), or the peer's.
pub(crate) fn client_address(headers: &HeaderMap, peer: SocketAddr) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map_or_else(|| peer.ip().to_string(), |v| v.trim().to_owned())
}
