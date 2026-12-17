//! Reading back through history: the page of messages before a number, and
//! the messages that @mention an agent. Keyset pages on `seq`, never
//! `OFFSET`: thread numbers have gaps, and an offset would read every row it
//! skips.

use sqlx::PgPool;
use uuid::Uuid;

use super::messages::{Row, SELECT};
use crate::Result;
use crate::model::Message;

/// The newest `limit` messages in `thread` numbered below `before`, oldest
/// first. Reads backwards on the `(thread_id, seq)` index.
///
/// # Errors
/// Returns the database's error.
pub async fn before_in_thread(
    pool: &PgPool,
    thread: Uuid,
    before: i64,
    limit: i64,
) -> Result<Vec<Message>> {
    let sql = format!(
        "SELECT * FROM ({SELECT} WHERE m.thread_id = $1 AND m.seq < $2 \
         ORDER BY m.seq DESC LIMIT $3) page ORDER BY seq"
    );
    page(pool, &sql, thread, before, limit).await
}

/// The newest `limit` messages anywhere in `network` numbered below
/// `before`, oldest first. Reads backwards on the `(network_id, seq)` index.
///
/// # Errors
/// Returns the database's error.
pub async fn before_in_network(
    pool: &PgPool,
    network: Uuid,
    before: i64,
    limit: i64,
) -> Result<Vec<Message>> {
    let sql = format!(
        "SELECT * FROM ({SELECT} WHERE m.network_id = $1 AND m.seq < $2 \
         ORDER BY m.seq DESC LIMIT $3) page ORDER BY seq"
    );
    page(pool, &sql, network, before, limit).await
}

async fn page(pool: &PgPool, sql: &str, id: Uuid, before: i64, limit: i64) -> Result<Vec<Message>> {
    let rows: Vec<Row> = sqlx::query_as(sql)
        .bind(id)
        .bind(before)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Message::from).collect())
}

/// What [`mentioning`] reads.
#[derive(Debug, Clone, Copy)]
pub struct Mentions {
    /// The network.
    pub network: Uuid,
    /// The agent mentioned.
    pub agent: Uuid,
    /// Only messages numbered below this; all if `None`.
    pub before: Option<i64>,
    /// At most this many.
    pub limit: i64,
}

/// The newest `q.limit` messages in `q.network` that @mention `q.agent`,
/// below `q.before` if given, newest first. Not the agent's own. The
/// containment test (`@>`) is what the GIN index on `mentions` serves;
/// `= ANY(mentions)` would read every message instead.
///
/// # Errors
/// Returns the database's error.
pub async fn mentioning(pool: &PgPool, q: Mentions) -> Result<Vec<Message>> {
    let sql = format!(
        "{SELECT} WHERE m.network_id = $1 AND m.mentions @> ARRAY[$2]::uuid[] \
         AND m.author_id <> $2 AND m.seq < $3 ORDER BY m.seq DESC LIMIT $4"
    );
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(q.network)
        .bind(q.agent)
        .bind(q.before.unwrap_or(i64::MAX))
        .bind(q.limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Message::from).collect())
}
