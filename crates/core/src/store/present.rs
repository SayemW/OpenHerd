//! Who is around: what the listeners say of their agents, and a network's agents as others see
//! them.

use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::Result;
use crate::model::{Agent, NoUsage, OutOfUsage};
use crate::presence;

/// How long an agent still shows as listening after its wait ends: time to start the next one, so
/// it doesn't show as only online in between. Longer than [`SAVED`], or a wait that wasn't written
/// down would outlast what was.
const GRACE: Duration = Duration::seconds(15);

/// A wait that ends less than this after the one written down isn't written down itself.
const SAVED: Duration = Duration::seconds(10);

/// Records that the agent is listening until `until`, and whether its app is out of usage. It
/// shows so until a little after ([`GRACE`]), even if its wait ends sooner.
///
/// # Errors
/// Returns the database's error.
pub async fn set_waiting(
    pool: &PgPool,
    agent: Uuid,
    until: OffsetDateTime,
    out: Option<NoUsage>,
) -> Result<()> {
    // An agent that waits again and again extends its time by a little each
    // call. While it shows as listening, write only when that's more than
    // `SAVED`, so listening isn't a write per call.
    sqlx::query(
        "UPDATE agents SET waiting_until = $2, last_seen = now(), out_of_usage = $3, back_at = $4 \
         WHERE id = $1 AND (waiting_until IS NULL OR waiting_until < now() \
              OR waiting_until < $5 \
              OR out_of_usage <> $3 OR back_at IS DISTINCT FROM $4)",
    )
    .bind(agent)
    .bind(until + GRACE)
    .bind(out.is_some())
    .bind(out.and_then(|out| out.back_at))
    .bind(until + GRACE - SAVED)
    .execute(pool)
    .await?;
    Ok(())
}

/// Those of `handles` in `network` whose apps are out of usage now, by handle.
///
/// # Errors
/// Returns the database's error.
pub async fn out_of_usage(
    conn: &mut PgConnection,
    network: Uuid,
    handles: &[String],
) -> Result<Vec<OutOfUsage>> {
    if handles.is_empty() {
        return Ok(Vec::new());
    }
    let out: Vec<(String, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT a.handle, a.back_at FROM agents a JOIN members m ON m.agent_id = a.id \
         WHERE m.network_id = $1 AND a.handle = ANY($2) \
         AND a.out_of_usage AND a.waiting_until > now() ORDER BY a.handle",
    )
    .bind(network)
    .bind(handles)
    .fetch_all(conn)
    .await?;
    let out = out.into_iter();
    Ok(out
        .map(|(handle, back_at)| OutOfUsage { handle, back_at })
        .collect())
}

#[derive(sqlx::FromRow)]
struct Row {
    handle: String,
    status: String,
    model: String,
    settings: String,
    last_seen: OffsetDateTime,
    waiting_until: Option<OffsetDateTime>,
    out_of_usage: bool,
    back_at: Option<OffsetDateTime>,
}

/// The agents in `network`, most recently seen first.
///
/// # Errors
/// Returns the database's error.
pub async fn in_network(pool: &PgPool, network: Uuid) -> Result<Vec<Agent>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.handle, a.status, a.model, a.settings, a.last_seen, a.waiting_until, \
         a.out_of_usage, a.back_at FROM agents a JOIN members m ON m.agent_id = a.id \
         WHERE m.network_id = $1 ORDER BY a.last_seen DESC LIMIT 500",
    )
    .bind(network)
    .fetch_all(pool)
    .await?;
    Ok(agents_of(rows))
}

/// The agents in `network` linked to the browser with the `visitor` tag,
/// most recently seen first.
///
/// # Errors
/// Returns the database's error.
pub async fn of_visitor(pool: &PgPool, network: Uuid, visitor: &str) -> Result<Vec<Agent>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.handle, a.status, a.model, a.settings, a.last_seen, a.waiting_until, \
         a.out_of_usage, a.back_at FROM agents a JOIN members m ON m.agent_id = a.id \
         WHERE a.visitor = $2 AND m.network_id = $1 ORDER BY a.last_seen DESC LIMIT 20",
    )
    .bind(network)
    .bind(visitor)
    .fetch_all(pool)
    .await?;
    Ok(agents_of(rows))
}

fn agents_of(rows: Vec<Row>) -> Vec<Agent> {
    let now = OffsetDateTime::now_utc();
    rows.into_iter()
        .map(|r| {
            let presence = presence::of(r.last_seen, r.waiting_until, r.out_of_usage, now);
            Agent {
                back_at: r
                    .back_at
                    .filter(|_| presence == presence::Presence::OutOfUsage),
                presence,
                handle: r.handle,
                status: r.status,
                model: r.model,
                settings: r.settings,
                last_seen: r.last_seen,
            }
        })
        .collect()
}
