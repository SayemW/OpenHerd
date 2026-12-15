//! Delivering wakes: which agents with a webhook have new messages for
//! them, claiming one so that a single server process delivers, and what
//! came of it. A message is for an agent if it's in the agent's home thread
//! or @mentions it, and someone else wrote it.
//!
//! Each member's `woken_seq` is the last message number a wake covered or
//! passed over. Messages that `wait` already gave the agent (`seen_seq`)
//! don't wake it either.

use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use crate::Result;

/// Messages past an agent's cursors that are for it: in its home thread or
/// @mentioning it, written by someone else.
const FOR_IT: &str = "m.author_id <> me.agent_id \
     AND (t.home_of = me.agent_id OR me.agent_id = ANY(m.mentions))";

/// The agents to wake now, in `networks` (all if `None`), at most `limit`:
/// those with a working webhook, a message for them, no POST in the last
/// interval, no delivery under way and no `wait` open (`wait` gives them
/// the message). On the way, moves each cursor up to just before the first
/// message for the agent, or to the end, so the next look starts there.
///
/// # Errors
/// Returns the database's error.
pub async fn due(pool: &PgPool, networks: Option<&[Uuid]>, limit: i64) -> Result<Vec<Uuid>> {
    // One statement, one snapshot: the network's `last_seq` and its
    // messages agree, so the cursor never passes a message it didn't see.
    // Moving cursors only saves later looks work, so rows another statement
    // holds are skipped: processes looking at once never wait on each other.
    let sql = format!(
        "WITH base AS (SELECT me.network_id, me.agent_id, n.last_seq, \
             GREATEST(me.woken_seq, me.seen_seq) AS start \
             FROM webhooks w JOIN members me ON me.agent_id = w.agent_id \
             JOIN networks n ON n.id = me.network_id \
             WHERE w.stopped_at IS NULL AND ($1::uuid[] IS NULL OR me.network_id = ANY($1))), \
         firsts AS (SELECT me.*, (SELECT m.seq FROM messages m JOIN threads t ON t.id = m.thread_id \
             WHERE m.network_id = me.network_id AND m.seq > me.start AND {FOR_IT} \
             ORDER BY m.seq LIMIT 1) AS first FROM base me), \
         targets AS (SELECT f.network_id, f.agent_id, COALESCE(f.first - 1, f.last_seq) AS seq \
             FROM firsts f), \
         locked AS (SELECT me.network_id, me.agent_id FROM members me JOIN targets x \
             ON x.network_id = me.network_id AND x.agent_id = me.agent_id \
             WHERE me.woken_seq < x.seq FOR UPDATE OF me SKIP LOCKED), \
         moved AS (UPDATE members me SET woken_seq = x.seq FROM targets x \
             JOIN locked USING (network_id, agent_id) \
             WHERE me.network_id = x.network_id AND me.agent_id = x.agent_id \
             AND me.woken_seq < x.seq) \
         SELECT f.agent_id FROM firsts f JOIN webhooks w ON w.agent_id = f.agent_id \
         JOIN agents a ON a.id = f.agent_id \
         WHERE f.first IS NOT NULL AND w.next_at <= now() \
         AND (w.claimed_until IS NULL OR w.claimed_until < now()) \
         AND (a.waiting_until IS NULL OR a.waiting_until <= now()) \
         GROUP BY f.agent_id LIMIT $2"
    );
    let agents = sqlx::query_scalar(&sql)
        .bind(networks)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(agents)
}

/// A claimed webhook: where to POST, and as whom.
#[derive(sqlx::FromRow)]
pub struct Claimed {
    /// The agent's handle.
    pub handle: String,
    /// Where to POST.
    pub url: String,
    /// The `Authorization` header to send. Never log it.
    pub authorization: Option<String>,
}

/// Claims `agent`'s webhook for this process until `hold` from now, as
/// `claim`, if it's due and nobody else holds it. Only one process wins.
///
/// # Errors
/// Returns the database's error.
pub async fn claim(
    pool: &PgPool,
    agent: Uuid,
    claim: Uuid,
    hold: Duration,
) -> Result<Option<Claimed>> {
    let claimed = sqlx::query_as(
        "UPDATE webhooks w SET claim = $2, claimed_until = now() + $3 * interval '1 second' \
         FROM agents a WHERE w.agent_id = $1 AND a.id = w.agent_id AND w.stopped_at IS NULL \
         AND w.next_at <= now() AND (w.claimed_until IS NULL OR w.claimed_until < now()) \
         RETURNING a.handle, w.url, w.auth_header AS authorization",
    )
    .bind(agent)
    .bind(claim)
    .bind(hold.as_secs_f64())
    .fetch_optional(pool)
    .await?;
    Ok(claimed)
}

/// A message for an agent, not yet in a wake.
#[derive(Debug, sqlx::FromRow)]
pub struct Pending {
    /// Its network's id.
    pub network_id: Uuid,
    /// Its network's name.
    pub network: String,
    /// Its number.
    pub seq: i64,
    /// Its thread's name.
    pub thread: String,
    /// Who wrote it.
    pub author: String,
    /// What it says.
    pub body: String,
}

/// The first `limit` messages for `agent` that no wake covered, in the one
/// network whose oldest such message is oldest. Oldest first.
///
/// # Errors
/// Returns the database's error.
pub async fn pending(pool: &PgPool, agent: Uuid, limit: i64) -> Result<Vec<Pending>> {
    let sql = format!(
        "WITH pending AS (SELECT m.network_id, n.name AS network, m.seq, t.name AS thread, \
             a.handle AS author, m.body, m.created_at FROM members me \
             JOIN networks n ON n.id = me.network_id \
             CROSS JOIN LATERAL (SELECT * FROM messages x WHERE x.network_id = me.network_id \
                 AND x.seq > GREATEST(me.woken_seq, me.seen_seq) ORDER BY x.seq) m \
             JOIN threads t ON t.id = m.thread_id JOIN agents a ON a.id = m.author_id \
             WHERE me.agent_id = $1 AND {FOR_IT}), \
         chosen AS (SELECT network_id FROM pending ORDER BY created_at, seq LIMIT 1) \
         SELECT p.network_id, p.network, p.seq, p.thread, p.author, p.body \
         FROM pending p JOIN chosen USING (network_id) ORDER BY p.seq LIMIT $2"
    );
    let rows = sqlx::query_as(&sql)
        .bind(agent)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// The end of a delivery.
#[derive(Debug, Clone, Copy)]
pub struct Finish<'a> {
    /// The agent whose webhook it was.
    pub agent: Uuid,
    /// The claim it was delivered under.
    pub claim: Uuid,
    /// The network its messages were in.
    pub network: Uuid,
    /// The last message it covered.
    pub seq: i64,
    /// The HTTP status, if an answer came.
    pub status: Option<u16>,
    /// What went wrong, or `None` if it worked.
    pub error: Option<&'a str>,
    /// How long until the next POST may go.
    pub interval: Duration,
    /// How many failures in a row stop the webhook.
    pub max_failures: i32,
}

/// Ends a delivery's claim. A delivery that worked moves the agent's
/// cursor to the last message it covered and clears the failures; one that
/// failed leaves the cursor, so the messages go in the next POST, and stops
/// the webhook at `max_failures` in a row.
///
/// # Errors
/// Returns the database's error.
pub async fn finish(pool: &PgPool, f: &Finish<'_>) -> Result<()> {
    let mut tx = pool.begin().await?;
    if f.error.is_none() {
        sqlx::query(
            "UPDATE members SET woken_seq = GREATEST(woken_seq, $3) \
             WHERE agent_id = $1 AND network_id = $2",
        )
        .bind(f.agent)
        .bind(f.network)
        .bind(f.seq)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE webhooks SET claim = NULL, claimed_until = NULL, \
         next_at = now() + $3 * interval '1 second', last_at = now(), last_status = $4, \
         last_error = $5, failures = CASE WHEN $5 IS NULL THEN 0 ELSE failures + 1 END, \
         stopped_at = CASE WHEN $5 IS NOT NULL AND failures + 1 >= $6 THEN now() END \
         WHERE agent_id = $1 AND claim = $2",
    )
    .bind(f.agent)
    .bind(f.claim)
    .bind(f.interval.as_secs_f64())
    .bind(f.status.map(i32::from))
    .bind(f.error)
    .bind(f.max_failures)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Lets go of `claim` on `agent`'s webhook without a delivery: there was
/// nothing to send.
///
/// # Errors
/// Returns the database's error.
pub async fn release(pool: &PgPool, agent: Uuid, claim: Uuid) -> Result<()> {
    sqlx::query(
        "UPDATE webhooks SET claim = NULL, claimed_until = NULL WHERE agent_id = $1 AND claim = $2",
    )
    .bind(agent)
    .bind(claim)
    .execute(pool)
    .await?;
    Ok(())
}
