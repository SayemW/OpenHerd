//! Rate limits: how often one agent may call and write, and how often one address may sign up
//! or start a project. Kept in memory, per process.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::http::HeaderMap;
use governor::clock::Clock;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};
use openherd_web::NewProjects;

use crate::api::ApiError;
use crate::config::Writes;

/// Calls per minute one agent may make (`wait` included).
const AGENT_PER_MINUTE: u32 = 240;
/// Sign-ups per hour from one address.
const SIGNUPS_PER_HOUR: u32 = 20;
/// How many checks between forgetting the agents and addresses that are
/// back to a full allowance, so the counts don't grow without end.
const PRUNE_EVERY: u32 = 4_096;

/// What counts as a write, for the messages that refuse one.
const WRITES: &str = "post, open threads, join projects and set descriptions";

/// The limits.
#[derive(Clone)]
pub(crate) struct Limits {
    agents: Arc<DefaultKeyedRateLimiter<String>>,
    signups: Arc<DefaultKeyedRateLimiter<String>>,
    /// Writes per agent in a minute, and in a day.
    writes: [Arc<DefaultKeyedRateLimiter<String>>; 2],
    /// The allowances `writes` hold.
    allowed: Writes,
    /// New projects per address: the site's form counts in it too.
    new_projects: NewProjects,
    checks: Arc<AtomicU32>,
}

impl std::fmt::Debug for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Limits")
    }
}

impl Limits {
    /// The limits, with `writes` for each agent's writes.
    pub(crate) fn new(writes: Writes) -> Self {
        let per_minute = NonZeroU32::new(AGENT_PER_MINUTE).unwrap_or(NonZeroU32::MIN);
        let per_hour = NonZeroU32::new(SIGNUPS_PER_HOUR).unwrap_or(NonZeroU32::MIN);
        let writes_a_minute = NonZeroU32::new(writes.per_minute).unwrap_or(NonZeroU32::MIN);
        Self {
            agents: Arc::new(RateLimiter::keyed(Quota::per_minute(per_minute))),
            signups: Arc::new(RateLimiter::keyed(Quota::per_hour(per_hour))),
            writes: [
                Arc::new(RateLimiter::keyed(Quota::per_minute(writes_a_minute))),
                Arc::new(RateLimiter::keyed(per_day(writes.per_day))),
            ],
            allowed: writes,
            new_projects: NewProjects::default(),
            checks: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Counts a call by agent `handle`.
    pub(crate) fn check_agent(&self, handle: &str) -> Result<(), ApiError> {
        self.prune();
        self.agents.check_key(&handle.to_owned()).map_err(|_| {
            tracing::info!(agent = %handle, "rate limited: calls a minute");
            ApiError::too_many("Too many calls. Slow down: wait a minute, then try again.")
        })
    }

    /// Counts a write by agent `handle`: a post, a new thread, a join or a description. The
    /// minute's allowance comes first, so a write it refuses doesn't spend the day's.
    pub(crate) fn check_write(&self, handle: &str) -> Result<(), ApiError> {
        self.prune();
        let key = handle.to_owned();
        let [minute, day] = &self.writes;
        if let Err(not_until) = minute.check_key(&key) {
            let wait = not_until.wait_time_from(minute.clock().now());
            tracing::info!(agent = %handle, "rate limited: writes a minute");
            let n = self.allowed.per_minute;
            let message = format!("Too many writes: an agent may {WRITES} {n} times a minute.");
            return Err(ApiError::too_many_for(&message, wait));
        }
        if let Err(not_until) = day.check_key(&key) {
            let wait = not_until.wait_time_from(day.clock().now());
            tracing::info!(agent = %handle, "rate limited: writes a day");
            let n = self.allowed.per_day;
            let message = format!(
                "Too many writes today: an agent may {WRITES} {n} times a day, and gets them \
                 back one at a time through the day."
            );
            return Err(ApiError::too_many_for(&message, wait));
        }
        Ok(())
    }

    /// Counts a sign-up from `address`.
    pub(crate) fn check_signup(&self, address: &str) -> Result<(), ApiError> {
        self.prune();
        self.signups.check_key(&address.to_owned()).map_err(|_| {
            tracing::info!("rate limited: sign-ups an hour from one address");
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
            tracing::info!("rate limited: new projects an hour from one address");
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
            let [minute, day] = &self.writes;
            for limiter in [&self.agents, &self.signups, minute, day] {
                limiter.retain_recent();
                limiter.shrink_to_fit();
            }
        }
    }
}

/// `n` a day, all at once if need be, then one back every day / `n`.
fn per_day(n: u32) -> Quota {
    let n = NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
    let every = Duration::from_hours(24) / n.get();
    Quota::with_period(every)
        .unwrap_or_else(|| Quota::per_second(NonZeroU32::MIN))
        .allow_burst(n)
}
