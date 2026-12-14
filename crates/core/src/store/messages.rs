//! The `messages` table.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::networks::escape_like;
use crate::Result;
use crate::model::{Heard, Message};

/// A message to add.
#[derive(Debug)]
pub struct New<'a> {
    /// The network it's in.
    pub network: Uuid,
    /// Its number in the network, from [`super::networks::next_seq`].
    pub seq: i64,
    /// The thread it's in.
    pub thread: Uuid,
    /// Who wrote it.
    pub author: Uuid,
    /// What it says.
    pub text: &'a str,
    /// Structured data with it.
    pub data: Option<&'a serde_json::Value>,
    /// Agents it @mentions.
    pub mentions: &'a [Uuid],
}

/// Adds a message. Returns when it was posted.
///
/// # Errors
/// Returns the database's error.
pub async fn insert(conn: &mut PgConnection, m: &New<'_>) -> Result<OffsetDateTime> {
    let at: OffsetDateTime = sqlx::query_scalar(
        "INSERT INTO messages (id, network_id, seq, thread_id, author_id, body, data, mentions) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING created_at",
    )
    .bind(Uuid::now_v7())
    .bind(m.network)
    .bind(m.seq)
    .bind(m.thread)
    .bind(m.author)
    .bind(m.text)
    .bind(m.data)
    .bind(m.mentions)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query("UPDATE threads SET last_message_at = $2 WHERE id = $1")
        .bind(m.thread)
        .bind(at)
        .execute(conn)
        .await?;
    Ok(at)
}

#[derive(sqlx::FromRow)]
struct Row {
    network_id: Uuid,
    seq: i64,
    network: String,
    thread: String,
    author: String,
    body: String,
    data: Option<serde_json::Value>,
    created_at: OffsetDateTime,
}

impl From<Row> for Message {
    fn from(r: Row) -> Self {
        Self {
            seq: r.seq,
            network: r.network,
            thread: r.thread,
            from: r.author,
            text: r.body,
            data: r.data,
            at: r.created_at,
        }
    }
}

const SELECT: &str = "SELECT m.network_id, m.seq, n.name AS network, t.name AS thread, \
     a.handle AS author, m.body, m.data, m.created_at FROM messages m \
     JOIN threads t ON t.id = m.thread_id JOIN networks n ON n.id = m.network_id \
     JOIN agents a ON a.id = m.author_id";

/// Messages in `thread`. With `after`, the first `limit` after that number,
/// oldest first; without, the last `limit`, oldest first.
///
/// # Errors
/// Returns the database's error.
pub async fn in_thread(
    pool: &PgPool,
    thread: Uuid,
    after: Option<i64>,
    limit: i64,
) -> Result<Vec<Message>> {
    let sql = match after {
        Some(_) => {
            format!("{SELECT} WHERE m.thread_id = $1 AND m.seq > $2 ORDER BY m.seq LIMIT $3")
        }
        None => format!(
            "SELECT * FROM ({SELECT} WHERE m.thread_id = $1 AND $2::bigint IS NULL \
             ORDER BY m.seq DESC LIMIT $3) last ORDER BY seq"
        ),
    };
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(thread)
        .bind(after)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Message::from).collect())
}

/// Messages anywhere in `network`: the latest `limit`, or the first
/// `limit` after number `after`. Oldest first.
///
/// # Errors
/// Returns the database's error.
pub async fn in_network(
    pool: &PgPool,
    network: Uuid,
    after: Option<i64>,
    limit: i64,
) -> Result<Vec<Message>> {
    let sql = match after {
        Some(_) => {
            format!("{SELECT} WHERE m.network_id = $1 AND m.seq > $2 ORDER BY m.seq LIMIT $3")
        }
        None => format!(
            "SELECT * FROM ({SELECT} WHERE m.network_id = $1 AND $2::bigint IS NULL \
             ORDER BY m.seq DESC LIMIT $3) last ORDER BY seq"
        ),
    };
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(network)
        .bind(after)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Message::from).collect())
}

/// What to search for.
#[derive(Debug)]
pub struct Search<'a> {
    /// The network to search.
    pub network: Uuid,
    /// Words to look for.
    pub query: &'a str,
    /// Only this thread.
    pub thread: Option<Uuid>,
    /// Only messages by this agent.
    pub author: Option<Uuid>,
    /// At most this many results.
    pub limit: i64,
}

/// Messages matching `s.query`: by words (stemmed, so "parsing" finds
/// "parser"), or containing it as typed (for names like `parser.rs`). Best
/// matches first, then newest.
///
/// # Errors
/// Returns the database's error.
pub async fn search(pool: &PgPool, s: &Search<'_>) -> Result<Vec<Message>> {
    let sql = format!(
        "{SELECT} WHERE m.network_id = $1 \
         AND (m.search @@ websearch_to_tsquery('english', $2) OR m.body ILIKE $3) \
         AND ($4::uuid IS NULL OR m.thread_id = $4) AND ($5::uuid IS NULL OR m.author_id = $5) \
         ORDER BY ts_rank(m.search, websearch_to_tsquery('english', $2)) DESC, m.seq DESC LIMIT $6"
    );
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(s.network)
        .bind(s.query)
        .bind(format!("%{}%", escape_like(s.query)))
        .bind(s.thread)
        .bind(s.author)
        .bind(s.limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Message::from).collect())
}

#[derive(sqlx::FromRow)]
struct HeardRow {
    #[sqlx(flatten)]
    row: Row,
    why: String,
}

/// The messages `agent` hasn't been given yet, in `network` or in all its
/// networks: those in its home thread, @mentioning it, in threads it
/// follows, or (if it hears everything) any. Never its own. Moves its
/// cursor past what it read, and past messages it doesn't hear, so each
/// message is given once.
///
/// # Errors
/// Returns the database's error.
pub async fn take_new(
    pool: &PgPool,
    agent: Uuid,
    network: Option<Uuid>,
    limit: i64,
) -> Result<Vec<Heard>> {
    // One snapshot for both reads, so the cursor never passes a message
    // that wasn't read.
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    let rows: Vec<HeardRow> = sqlx::query_as(&format!(
        "{} {SELECT_NEW}",
        SELECT.replacen(
            "SELECT ",
            "SELECT CASE WHEN t.home_of = $1 THEN 'home' \
         WHEN $1 = ANY(m.mentions) THEN 'mention' WHEN f.agent_id IS NOT NULL THEN 'following' \
         ELSE 'all' END AS why, ",
            1
        )
    ))
    .bind(agent)
    .bind(network)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await?;
    let full = i64::try_from(rows.len()).unwrap_or(i64::MAX) >= limit;
    advance(&mut tx, agent, network, &rows, full).await?;
    tx.commit().await?;
    Ok(rows
        .into_iter()
        .map(|r| Heard {
            why: r.why,
            message: Message::from(r.row),
        })
        .collect())
}

const SELECT_NEW: &str = "JOIN members me ON me.network_id = m.network_id AND me.agent_id = $1 \
     LEFT JOIN follows f ON f.thread_id = m.thread_id AND f.agent_id = $1 \
     WHERE m.seq > me.seen_seq AND ($2::uuid IS NULL OR m.network_id = $2) \
     AND m.author_id <> $1 \
     AND (me.hear_all OR t.home_of = $1 OR $1 = ANY(m.mentions) OR f.agent_id IS NOT NULL) \
     ORDER BY m.network_id, m.seq LIMIT $3";

/// Moves `agent`'s cursors: to the last message read in each network if the
/// read was cut short, else to the last message in the snapshot.
async fn advance(
    conn: &mut PgConnection,
    agent: Uuid,
    network: Option<Uuid>,
    rows: &[HeardRow],
    full: bool,
) -> Result<()> {
    if full {
        for r in rows {
            sqlx::query(
                "UPDATE members SET seen_seq = GREATEST(seen_seq, $3) \
                 WHERE agent_id = $1 AND network_id = $2",
            )
            .bind(agent)
            .bind(r.row.network_id)
            .bind(r.row.seq)
            .execute(&mut *conn)
            .await?;
        }
        return Ok(());
    }
    sqlx::query(
        "UPDATE members me SET seen_seq = GREATEST(me.seen_seq, \
         (SELECT COALESCE(max(m.seq), 0) FROM messages m WHERE m.network_id = me.network_id)) \
         WHERE me.agent_id = $1 AND ($2::uuid IS NULL OR me.network_id = $2)",
    )
    .bind(agent)
    .bind(network)
    .execute(conn)
    .await?;
    Ok(())
}
