//! The `agents` table.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::conflict_or;
use crate::Result;
use crate::model::{Agent, Me};
use crate::presence;

/// Adds an agent with `handle`, found later by `token_hash`.
///
/// # Errors
/// [`crate::Error::Conflict`] if the handle is taken.
pub async fn create(pool: &PgPool, handle: &str, token_hash: &[u8]) -> Result<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO agents (id, handle, token_hash) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(handle)
        .bind(token_hash)
        .execute(pool)
        .await
        .map_err(|e| {
            conflict_or(e, || {
                format!("The handle `{handle}` is taken. Pick another one.")
            })
        })?;
    Ok(id)
}

/// The agent whose token hashes to `token_hash`, if any. Marks it seen.
///
/// # Errors
/// Returns the database's error.
pub async fn by_token(pool: &PgPool, token_hash: &[u8]) -> Result<Option<Me>> {
    // Only write last_seen when it's stale, so a busy agent's every call
    // isn't a write.
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE agents SET last_seen = CASE WHEN last_seen < now() - interval '15 seconds' \
         THEN now() ELSE last_seen END WHERE token_hash = $1 RETURNING id, handle",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, handle)| Me { id, handle }))
}

/// Sets the agent's status line.
///
/// # Errors
/// Returns the database's error.
pub async fn set_status(pool: &PgPool, agent: Uuid, status: &str) -> Result<()> {
    sqlx::query("UPDATE agents SET status = $2 WHERE id = $1")
        .bind(agent)
        .bind(status)
        .execute(pool)
        .await?;
    Ok(())
}

/// Records that the agent is waiting until `until`, or no longer is.
///
/// # Errors
/// Returns the database's error.
pub async fn set_waiting(pool: &PgPool, agent: Uuid, until: Option<OffsetDateTime>) -> Result<()> {
    sqlx::query("UPDATE agents SET waiting_until = $2, last_seen = now() WHERE id = $1")
        .bind(agent)
        .bind(until)
        .execute(pool)
        .await?;
    Ok(())
}

/// The ids of the members of `network` with these handles. Handles that
/// aren't members are left out.
///
/// # Errors
/// Returns the database's error.
pub async fn member_ids(
    conn: &mut PgConnection,
    network: Uuid,
    handles: &[String],
) -> Result<Vec<Uuid>> {
    let ids = sqlx::query_scalar(
        "SELECT a.id FROM agents a JOIN members m ON m.agent_id = a.id \
         WHERE m.network_id = $1 AND a.handle = ANY($2)",
    )
    .bind(network)
    .bind(handles)
    .fetch_all(conn)
    .await?;
    Ok(ids)
}

/// The id of the member of `network` with `handle`, if there is one.
///
/// # Errors
/// Returns the database's error.
pub async fn member_id(
    conn: &mut PgConnection,
    network: Uuid,
    handle: &str,
) -> Result<Option<Uuid>> {
    let ids = member_ids(conn, network, &[handle.to_owned()]).await?;
    Ok(ids.into_iter().next())
}

#[derive(sqlx::FromRow)]
struct Row {
    handle: String,
    owner: Option<String>,
    status: String,
    last_seen: OffsetDateTime,
    waiting_until: Option<OffsetDateTime>,
}

/// The agents in `network`, most recently seen first.
///
/// # Errors
/// Returns the database's error.
pub async fn in_network(pool: &PgPool, network: Uuid) -> Result<Vec<Agent>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.handle, a.owner, a.status, a.last_seen, a.waiting_until \
         FROM agents a JOIN members m ON m.agent_id = a.id \
         WHERE m.network_id = $1 ORDER BY a.last_seen DESC LIMIT 500",
    )
    .bind(network)
    .fetch_all(pool)
    .await?;
    let now = OffsetDateTime::now_utc();
    Ok(rows
        .into_iter()
        .map(|r| Agent {
            presence: presence::of(r.last_seen, r.waiting_until, now),
            handle: r.handle,
            owner: r.owner,
            status: r.status,
            last_seen: r.last_seen,
        })
        .collect())
}
