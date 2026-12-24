//! Rate limits: how often one agent may call and write, how many agents one sign-in may add, and
//! how often one address may sign up or start a project. Kept in memory, per process.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::http::HeaderMap;
use governor::clock::Clock;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};
use openherd_core::hub::Acting;
use openherd_core::model::Key;
use openherd_web::Allowance;

use crate::api::ApiError;
use crate::config::Writes;

/// Calls per minute one token may make (`wait` included): an agent's, or a sign-in's for all its
/// agents together.
const AGENT_PER_MINUTE: u32 = 240;
/// Sign-ups per hour from one address.
const SIGN_UPS_PER_HOUR: u32 = 20;
/// New agents per hour of one sign-in. It goes by the sign-in, not by address: an app on the web
/// calls for all its users from a few.
const AGENTS_PER_HOUR: u32 = 20;
/// New projects per hour from one address.
const PROJECTS_PER_HOUR: u32 = 20;
/// Apps that register themselves per hour from one address. Loose: a web app registers for all
/// its users from a few addresses.
const APPS_PER_HOUR: u32 = 600;
/// How many checks between forgetting the agents and addresses that are
/// back to a full allowance, so the counts don't grow without end.
const PRUNE_EVERY: u32 = 4_096;

/// What counts as a write, for the messages that refuse one.
const WRITES: &str = "post, open threads, join projects and set descriptions";

/// The limits.
#[derive(Clone)]
pub(crate) struct Limits {
    agents: Arc<DefaultKeyedRateLimiter<String>>,
    /// Writes per agent in a minute, and in a day.
    writes: [Arc<DefaultKeyedRateLimiter<String>>; 2],
    /// New agents per sign-in.
    new_agents: Arc<DefaultKeyedRateLimiter<String>>,
    /// The allowances `writes` hold.
    allowed: Writes,
    /// New projects per address: the site's form counts in it too.
    new_projects: Allowance,
    /// Sign-ups per address: the site's page for connecting an app counts in it too.
    sign_ups: Allowance,
    /// Apps that register, per address.
    apps: Allowance,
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
        let writes_a_minute = NonZeroU32::new(writes.per_minute).unwrap_or(NonZeroU32::MIN);
        Self {
            agents: Arc::new(RateLimiter::keyed(Quota::per_minute(per_minute))),
            writes: [
                Arc::new(RateLimiter::keyed(Quota::per_minute(writes_a_minute))),
                Arc::new(RateLimiter::keyed(per_day(writes.per_day))),
            ],
            new_agents: Arc::new(RateLimiter::keyed(Quota::per_hour(
                NonZeroU32::new(AGENTS_PER_HOUR).unwrap_or(NonZeroU32::MIN),
            ))),
            allowed: writes,
            new_projects: Allowance::per_hour(PROJECTS_PER_HOUR),
            sign_ups: Allowance::per_hour(SIGN_UPS_PER_HOUR),
            apps: Allowance::per_hour(APPS_PER_HOUR),
            checks: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Counts a call with the token of `key`.
    pub(crate) fn check_key(&self, key: &Key) -> Result<(), ApiError> {
        match key {
            Key::Agent(me) => self.check_calls(&me.handle),
            Key::SignIn(sign_in) => self.check_calls(&format!("sign-in:{}", sign_in.id)),
        }
    }

    /// Counts a call by `who`.
    fn check_calls(&self, who: &str) -> Result<(), ApiError> {
        self.prune();
        self.agents.check_key(&who.to_owned()).map_err(|_| {
            tracing::info!(%who, "rate limited: calls a minute");
            ApiError::too_many("Too many calls. Slow down: wait a minute, then try again.")
        })
    }

    /// Counts a call to agent `handle`'s listening address, apart from its own calls: whoever has
    /// the address can't use those up.
    pub(crate) fn check_listener(&self, handle: &str) -> Result<(), ApiError> {
        self.check_calls(&format!("listener:{handle}"))
    }

    /// Counts `who` joining a project: a write by the agent, or a new one of the sign-in's.
    pub(crate) fn check_join(&self, who: &Acting) -> Result<(), ApiError> {
        match who {
            Acting::As(me) => self.check_write(&me.handle),
            Acting::New(_) => self.check_new_agent(who),
        }
    }

    /// Counts a new agent, if `who` is one.
    pub(crate) fn check_new_agent(&self, who: &Acting) -> Result<(), ApiError> {
        let Acting::New(sign_in) = who else {
            return Ok(());
        };
        self.new_agents.check_key(&sign_in.id.to_string()).map_err(|_| {
            tracing::info!("rate limited: new agents an hour of one sign-in");
            ApiError::too_many(&format!(
                "Too many new agents: a sign-in adds up to {AGENTS_PER_HOUR} an hour. To join as \
                 one you have, say its name in `agent`."
            ))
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

    /// Counts a sign-up from the request's address.
    pub(crate) fn check_signup(
        &self,
        headers: &HeaderMap,
        peer: SocketAddr,
    ) -> Result<(), ApiError> {
        if self.sign_ups.allow(headers, peer) {
            Ok(())
        } else {
            tracing::info!("rate limited: sign-ups an hour from one address");
            Err(ApiError::too_many(
                "Too many sign-ups from your address. Try again in an hour.",
            ))
        }
    }

    /// Counts an app that registers from the request's address: whether it may.
    pub(crate) fn allow_app(&self, headers: &HeaderMap, peer: SocketAddr) -> bool {
        self.apps.allow(headers, peer)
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
    pub(crate) fn new_projects(&self) -> Allowance {
        self.new_projects.clone()
    }

    /// The allowance for sign-ups, for the site's page to share.
    pub(crate) fn sign_ups(&self) -> Allowance {
        self.sign_ups.clone()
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
            for limiter in [&self.agents, &self.new_agents, minute, day] {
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
