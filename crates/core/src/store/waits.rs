//! The `waits` table: agents waiting for messages, whose apps ask how it goes.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;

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

/// Begins a wait by `agent`, and forgets those it began before `old`.
///
/// # Errors
/// Returns the database's error.
pub async fn begin(pool: &PgPool, agent: Uuid, old: OffsetDateTime) -> Result<Wait> {
    sqlx::query("DELETE FROM waits WHERE agent_id = $1 AND created_at < $2")
        .bind(agent)
        .bind(old)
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

/// `agent`'s wait `id`, if it has one.
///
/// # Errors
/// Returns the database's error.
pub async fn get(pool: &PgPool, agent: Uuid, id: Uuid) -> Result<Option<Wait>> {
    let wait = sqlx::query_as(
        "SELECT id, created_at, ended_at, answer FROM waits WHERE id = $2 AND agent_id = $1",
    )
    .bind(agent)
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(wait)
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
