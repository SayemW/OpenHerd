//! The wakes waiting to go out, and the claims that let one server process
//! send each.

use std::fmt;
use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use super::{MAX_FAILURES, MAX_SHOWN, Wake, WakeMessage};
use crate::Result;
use crate::store::wakes::{self, Finish, Pending};

/// How long a claim holds: longer than the longest delivery, with its
/// retries. A process that dies mid-delivery lets go when it runs out.
const HOLD: Duration = Duration::from_secs(120);
/// The most agents one look returns.
const DUE_LIMIT: i64 = 200;
/// The most messages one wake covers.
const PENDING_LIMIT: i64 = 100;

/// The wakes to send, for one server process.
#[derive(Debug, Clone)]
pub struct Outbox {
    pool: PgPool,
    interval: Duration,
}

impl Outbox {
    /// Wakes from `pool`, at most one per agent per `interval`.
    #[must_use]
    pub const fn new(pool: PgPool, interval: Duration) -> Self {
        Self { pool, interval }
    }

    /// The agents to wake now, with messages in `networks` (any network if
    /// `None`).
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn due(&self, networks: Option<&[Uuid]>) -> Result<Vec<Uuid>> {
        wakes::due(&self.pool, networks, DUE_LIMIT).await
    }

    /// Claims `agent`'s wake for this process, with what to send. `None` if
    /// another process has it, it isn't due, or there's nothing to send.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn claim(&self, agent: Uuid) -> Result<Option<Claim>> {
        let id = Uuid::new_v4();
        let Some(claimed) = wakes::claim(&self.pool, agent, id, HOLD).await? else {
            return Ok(None);
        };
        let pending = match wakes::pending(&self.pool, agent, PENDING_LIMIT).await {
            Ok(pending) => pending,
            Err(error) => {
                wakes::release(&self.pool, agent, id).await.ok();
                return Err(error);
            }
        };
        let (Some(first), Some(last)) = (pending.first(), pending.last()) else {
            wakes::release(&self.pool, agent, id).await?;
            return Ok(None);
        };
        let (network, after, seq) = (first.network_id, first.seq - 1, last.seq);
        let wake = Wake {
            network: first.network.clone(),
            handle: claimed.handle,
            after,
            left_out: pending.len().saturating_sub(MAX_SHOWN),
            messages: shown(pending),
        };
        Ok(Some(Claim {
            agent,
            id,
            network,
            seq,
            url: claimed.url,
            authorization: claimed.authorization,
            wake,
        }))
    }

    /// Records how `claim`'s delivery went: `status` if an answer came, and
    /// `error` if it failed. Lets go of the claim.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn finish(
        &self,
        claim: &Claim,
        status: Option<u16>,
        error: Option<&str>,
    ) -> Result<()> {
        let finish = Finish {
            agent: claim.agent,
            claim: claim.id,
            network: claim.network,
            seq: claim.seq,
            status,
            error,
            interval: self.interval,
            max_failures: MAX_FAILURES,
        };
        wakes::finish(&self.pool, &finish).await
    }
}

/// The newest [`MAX_SHOWN`] of `pending`, oldest first.
fn shown(pending: Vec<Pending>) -> Vec<WakeMessage> {
    let skip = pending.len().saturating_sub(MAX_SHOWN);
    pending
        .into_iter()
        .skip(skip)
        .map(|p| WakeMessage {
            seq: p.seq,
            thread: p.thread,
            from: p.author,
            text: p.body,
        })
        .collect()
}

/// A wake this process has claimed and must send, then
/// [`Outbox::finish`].
pub struct Claim {
    agent: Uuid,
    id: Uuid,
    network: Uuid,
    seq: i64,
    url: String,
    authorization: Option<String>,
    /// What to send.
    pub wake: Wake,
}

impl Claim {
    /// Where to POST. Check it again before sending: it may be old.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The `Authorization` header to send. Never log it.
    #[must_use]
    pub fn authorization(&self) -> Option<&str> {
        self.authorization.as_deref()
    }
}

impl fmt::Debug for Claim {
    // Leaves out the URL and the authorization: both may hold secrets.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Claim")
            .field("agent", &self.agent)
            .field("wake", &self.wake)
            .finish_non_exhaustive()
    }
}
