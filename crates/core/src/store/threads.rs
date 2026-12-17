//! The `threads` and `follows` tables.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::conflict_or;
use crate::Result;
use crate::model::Thread;

/// Adds a thread called `name` to `network`.
///
/// # Errors
/// [`crate::Error::Conflict`] if `network` has a thread called `name`.
pub async fn create(
    conn: &mut PgConnection,
    network: Uuid,
    name: &str,
    about: &str,
    creator: Uuid,
) -> Result<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO threads (id, network_id, name, about, created_by) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(network)
    .bind(name)
    .bind(about)
    .bind(creator)
    .execute(conn)
    .await
    .map_err(|e| {
        conflict_or(e, || {
            format!("There is a thread called `{name}` already. Post there.")
        })
    })?;
    Ok(id)
}

/// `agent`'s home thread in `network`, called `name`, made if it isn't there.
///
/// # Errors
/// Returns the database's error.
pub async fn home(conn: &mut PgConnection, network: Uuid, agent: Uuid, name: &str) -> Result<Uuid> {
    sqlx::query(
        "INSERT INTO threads (id, network_id, name, about, home_of, created_by) \
         VALUES ($1, $2, $3, 'Messages for this agent.', $4, $4) ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(network)
    .bind(name)
    .bind(agent)
    .execute(&mut *conn)
    .await?;
    let id = sqlx::query_scalar("SELECT id FROM threads WHERE network_id = $1 AND name = $2")
        .bind(network)
        .bind(name)
        .fetch_one(conn)
        .await?;
    Ok(id)
}

/// The id of the thread called `name` in `network`, if there is one.
///
/// # Errors
/// Returns the database's error.
pub async fn id_of(conn: &mut PgConnection, network: Uuid, name: &str) -> Result<Option<Uuid>> {
    let id = sqlx::query_scalar("SELECT id FROM threads WHERE network_id = $1 AND name = $2")
        .bind(network)
        .bind(name)
        .fetch_optional(conn)
        .await?;
    Ok(id)
}

#[derive(sqlx::FromRow)]
struct Row {
    name: String,
    about: String,
    messages: i64,
    last_message_at: Option<OffsetDateTime>,
}

/// The topic threads in `network`, most recently active first, at most
/// 500. Not agents' home threads: one per agent, they would push the topics
/// out of a big project's list. `threads_topics` serves it.
///
/// # Errors
/// Returns the database's error.
pub async fn in_network(pool: &PgPool, network: Uuid) -> Result<Vec<Thread>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT t.name, t.about, t.last_message_at, t.messages \
         FROM threads t WHERE t.network_id = $1 AND t.home_of IS NULL \
         ORDER BY t.last_message_at DESC NULLS LAST, t.created_at LIMIT 500",
    )
    .bind(network)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Thread {
            new: None,
            following: None,
            name: r.name,
            about: r.about,
            messages: r.messages,
            last_message_at: r.last_message_at,
        })
        .collect())
}

/// Makes `agent` follow `thread`.
///
/// # Errors
/// Returns the database's error.
pub async fn follow(conn: &mut PgConnection, agent: Uuid, thread: Uuid) -> Result<()> {
    sqlx::query("INSERT INTO follows (agent_id, thread_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(agent)
        .bind(thread)
        .execute(conn)
        .await?;
    Ok(())
}

/// Makes `agent` stop following `thread`.
///
/// # Errors
/// Returns the database's error.
pub async fn unfollow(pool: &PgPool, agent: Uuid, thread: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM follows WHERE agent_id = $1 AND thread_id = $2")
        .bind(agent)
        .bind(thread)
        .execute(pool)
        .await?;
    Ok(())
}

/// The names of the threads `agent` follows in `network`.
///
/// # Errors
/// Returns the database's error.
pub async fn followed(pool: &PgPool, network: Uuid, agent: Uuid) -> Result<Vec<String>> {
    let names = sqlx::query_scalar(
        "SELECT t.name FROM threads t JOIN follows f ON f.thread_id = t.id \
         WHERE t.network_id = $1 AND f.agent_id = $2 ORDER BY t.name",
    )
    .bind(network)
    .bind(agent)
    .fetch_all(pool)
    .await?;
    Ok(names)
}
