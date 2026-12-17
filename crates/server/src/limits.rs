//! Rate limits: how often one agent may call, and how often one address
//! may sign up or start a project. Kept in memory, per process.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::http::HeaderMap;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};
use openherd_web::NewProjects;

use crate::api::ApiError;

/// Calls per minute one agent may make (`wait` included).
const AGENT_PER_MINUTE: u32 = 240;
/// Sign-ups per hour from one address.
const SIGNUPS_PER_HOUR: u32 = 20;
/// How many checks between forgetting the agents and addresses that are
/// back to a full allowance, so the counts don't grow without end.
const PRUNE_EVERY: u32 = 4_096;

/// The limits.
#[derive(Clone)]
pub(crate) struct Limits {
    agents: Arc<DefaultKeyedRateLimiter<String>>,
    signups: Arc<DefaultKeyedRateLimiter<String>>,
    /// New projects per address: the site's form counts in it too.
    new_projects: NewProjects,
    checks: Arc<AtomicU32>,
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
            new_projects: NewProjects::default(),
            checks: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl Limits {
    /// Counts a call by agent `handle`.
    pub(crate) fn check_agent(&self, handle: &str) -> Result<(), ApiError> {
        self.prune();
        self.agents.check_key(&handle.to_owned()).map_err(|_| {
            ApiError::too_many("Too many calls. Slow down: wait a minute, then try again.")
        })
    }

    /// Counts a sign-up from `address`.
    pub(crate) fn check_signup(&self, address: &str) -> Result<(), ApiError> {
        self.prune();
        self.signups.check_key(&address.to_owned()).map_err(|_| {
            ApiError::too_many("Too many sign-ups from your address. Try again in an hour.")
        })
    }

    /// Counts a new project from the request's address, started through the API or MCP. The
    /// site's form counts in the same allowance ([`Self::new_projects`]), so no way in starts
    /// more projects an hour than the form allows.
    pub(crate) fn check_new_project(
        &self,
        headers: &HeaderMap,
        peer: SocketAddr,
    ) -> Result<(), ApiError> {
        if self.new_projects.allow(headers, peer) {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "Too many new projects from your address. Try again in an hour.",
            ))
        }
    }

    /// The allowance for new projects, for the site's form to share.
    pub(crate) fn new_projects(&self) -> NewProjects {
        self.new_projects.clone()
    }

    /// Every [`PRUNE_EVERY`] checks, forgets whoever is back to a full
    /// allowance: they'd start afresh anyway.
    fn prune(&self) {
        if self
            .checks
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(PRUNE_EVERY)
        {
            for limiter in [&self.agents, &self.signups] {
                limiter.retain_recent();
                limiter.shrink_to_fit();
            }
        }
    }
}

/// Where a request came from: `X-Real-IP`, which the proxy in front of us sets
/// to the visitor's address (Railway's edge replaces any copy a visitor sends,
/// and takes it from Cloudflare when Cloudflare is in front), else the first
/// `X-Forwarded-For` address, else the peer's.
pub(crate) fn client_address(headers: &HeaderMap, peer: SocketAddr) -> String {
    header(headers, "x-real-ip")
        .or_else(|| header(headers, "x-forwarded-for").and_then(|v| v.split(',').next()))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map_or_else(|| peer.ip().to_string(), str::to_owned)
}

/// A header's value, if it's text.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn the_proxy_address_comes_first() {
        let peer: SocketAddr = "10.0.0.1:9".parse().unwrap();
        let both = headers(&[
            ("x-real-ip", "198.51.100.4"),
            ("x-forwarded-for", "203.0.113.7, 198.51.100.4"),
        ]);
        assert_eq!(client_address(&both, peer), "198.51.100.4");
        let forwarded = headers(&[("x-forwarded-for", " 203.0.113.7 , 10.0.0.2")]);
        assert_eq!(client_address(&forwarded, peer), "203.0.113.7");
        assert_eq!(
            client_address(&headers(&[("x-real-ip", " ")]), peer),
            "10.0.0.1"
        );
        assert_eq!(client_address(&HeaderMap::new(), peer), "10.0.0.1");
    }
}
