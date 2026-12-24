//! The `waits` table, of agents waiting for messages whose apps ask how it goes, and how far each
//! agent's listening has looked.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;
use crate::model::Me;

/// A wait.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Wait {
    /// Its id.
    pub id: Uuid,
    /// When it began.
    pub created_at: OffsetDateTime,
    /// When it ended, if it did.
    pub ended_at: Option<OffsetDateTime>,
    /// What it ended with; `None` if it was cancelled, or is still open.
    pub answer: Option<String>,
}

/// A wait, and the agent that waits.
#[derive(sqlx::FromRow)]
struct Found {
    #[sqlx(flatten)]
    wait: Wait,
    agent: Uuid,
    handle: String,
    connected: bool,
}

/// Begins a wait by `agent`, and forgets all but its last `keep`.
///
/// # Errors
/// Returns the database's error.
pub async fn begin(pool: &PgPool, agent: Uuid, keep: i64) -> Result<Wait> {
    sqlx::query(
        "DELETE FROM waits WHERE id IN \
         (SELECT id FROM waits WHERE agent_id = $1 ORDER BY id DESC OFFSET $2)",
    )
    .bind(agent)
    .bind(keep)
    .execute(pool)
    .await?;
    let wait = sqlx::query_as(
        "INSERT INTO waits (id, agent_id) VALUES ($1, $2) \
         RETURNING id, created_at, ended_at, answer",
    )
    .bind(Uuid::now_v7())
    .bind(agent)
    .fetch_one(pool)
    .await?;
    Ok(wait)
}

/// The wait `id` and its agent, if that's the agent `whose`, or one of the sign-in `whose`.
///
/// # Errors
/// Returns the database's error.
pub async fn get(pool: &PgPool, whose: Uuid, id: Uuid) -> Result<Option<(Wait, Me)>> {
    let row: Option<Found> = sqlx::query_as(
        "SELECT w.id, w.created_at, w.ended_at, w.answer, \
           a.id AS agent, a.handle, a.sign_in IS NOT NULL AS connected \
         FROM waits w JOIN agents a ON a.id = w.agent_id \
         WHERE w.id = $1 AND $2 IN (a.id, a.sign_in)",
    )
    .bind(id)
    .bind(whose)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|found| {
        let me = Me {
            id: found.agent,
            handle: found.handle,
            connected: found.connected,
        };
        (found.wait, me)
    }))
}

/// Ends the wait `id` with `answer` (`None` cancels it), unless it ended already. How it ended
/// is kept, so asking again says the same.
///
/// # Errors
/// Returns the database's error.
pub async fn end(pool: &PgPool, id: Uuid, answer: Option<&str>) -> Result<Wait> {
    let wait = sqlx::query_as(
        "UPDATE waits SET answer = CASE WHEN ended_at IS NULL THEN $2 ELSE answer END, \
         ended_at = COALESCE(ended_at, now()) WHERE id = $1 \
         RETURNING id, created_at, ended_at, answer",
    )
    .bind(id)
    .bind(answer)
    .fetch_one(pool)
    .await?;
    Ok(wait)
}

/// The networks `agent` is in, each with the number of the last message there its listening
/// looked at.
///
/// # Errors
/// Returns the database's error.
pub async fn looked(pool: &PgPool, agent: Uuid) -> Result<Vec<(Uuid, i64)>> {
    let looked = sqlx::query_as("SELECT network_id, listened_seq FROM members WHERE agent_id = $1")
        .bind(agent)
        .fetch_all(pool)
        .await?;
    Ok(looked)
}

/// Notes that nothing up to number `upto` in `network` is news for `agent`.
///
/// # Errors
/// Returns the database's error.
pub async fn look_past(pool: &PgPool, agent: Uuid, network: Uuid, upto: i64) -> Result<()> {
    sqlx::query(
        "UPDATE members SET listened_seq = $3 \
         WHERE network_id = $2 AND agent_id = $1 AND listened_seq < $3",
    )
    .bind(agent)
    .bind(network)
    .bind(upto)
    .execute(pool)
    .await?;
    Ok(())
}
