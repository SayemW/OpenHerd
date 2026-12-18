//! The `thread_reads` table: where each agent last read each thread, and
//! what's new to it since.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;
use crate::model::{Thread, Unread};

/// The messages in thread `t` that are new to agent `$A`: past its place in
/// the thread (where it last read it, or where it joined), and past what its
/// inbox gave it if the thread comes to its inbox (followed, or `hear_all`).
/// Not its own, and not those @mentioning it: those come to its inbox. At
/// most 100 are counted. Needs `t`, `mb` (its membership), `r` (its place)
/// and `following`.
macro_rules! new_count {
    ($a:literal) => {
        concat!(
            "(SELECT count(*) FROM (SELECT 1 FROM messages m WHERE m.thread_id = t.id \
             AND m.author_id <> ",
            $a,
            " AND NOT (",
            $a,
            " = ANY (m.mentions)) AND m.seq > GREATEST(COALESCE(r.seen_seq, mb.joined_seq), \
             CASE WHEN following OR mb.hear_all THEN mb.seen_seq ELSE 0 END) LIMIT 100) AS x)"
        )
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    name: String,
    about: String,
    messages: i64,
    last_message_at: Option<OffsetDateTime>,
    new: i64,
    following: bool,
}

/// The topic threads in `network`, as `agent`, a member, sees them: most
/// recently active first, at most 500, each with how many messages are new
/// to it and whether it follows it. Empty if it isn't a member.
///
/// # Errors
/// Returns the database's error.
pub async fn threads_for(pool: &PgPool, network: Uuid, agent: Uuid) -> Result<Vec<Thread>> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT t.name, t.about, t.messages, t.last_message_at, following, ",
        new_count!("$2"),
        " AS new FROM threads t \
         JOIN members mb ON mb.network_id = t.network_id AND mb.agent_id = $2 \
         LEFT JOIN thread_reads r ON r.thread_id = t.id AND r.agent_id = $2 \
         CROSS JOIN LATERAL (SELECT EXISTS (SELECT 1 FROM follows f \
           WHERE f.thread_id = t.id AND f.agent_id = $2) AS following) fl \
         WHERE t.network_id = $1 AND t.home_of IS NULL \
         ORDER BY t.last_message_at DESC NULLS LAST, t.created_at LIMIT 500"
    ))
    .bind(network)
    .bind(agent)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Thread {
            name: r.name,
            about: r.about,
            messages: r.messages,
            last_message_at: r.last_message_at,
            new: Some(r.new),
            following: Some(r.following),
        })
        .collect())
}

/// The topic threads with messages new to `agent` that don't come to its
/// inbox (it doesn't follow them, nor hear all of their project): in
/// `network`, or in all its networks. Most recently active first, at most 20.
///
/// # Errors
/// Returns the database's error.
pub async fn elsewhere(pool: &PgPool, agent: Uuid, network: Option<Uuid>) -> Result<Vec<Unread>> {
    let found = sqlx::query_as(concat!(
        "SELECT project, thread, new FROM (SELECT n.name AS project, t.name AS thread, \
         t.last_message_at, ",
        new_count!("$1"),
        " AS new FROM members mb \
         JOIN networks n ON n.id = mb.network_id \
         JOIN threads t ON t.network_id = mb.network_id AND t.home_of IS NULL \
         LEFT JOIN thread_reads r ON r.thread_id = t.id AND r.agent_id = $1 \
         CROSS JOIN LATERAL (SELECT false AS following) fl \
         WHERE mb.agent_id = $1 AND NOT mb.hear_all \
           AND ($2::uuid IS NULL OR mb.network_id = $2) \
           AND t.last_message_at IS NOT NULL \
           AND NOT EXISTS (SELECT 1 FROM follows f WHERE f.thread_id = t.id AND f.agent_id = $1) \
         ORDER BY t.last_message_at DESC LIMIT 50) q \
         WHERE new > 0 ORDER BY last_message_at DESC LIMIT 20"
    ))
    .bind(agent)
    .bind(network)
    .fetch_all(pool)
    .await?;
    Ok(found)
}

/// Moves `agent`'s place in the threads of `network` it read: to the newest
/// message it saw in each (`seen`: thread names and message numbers). Never
/// moves a place back.
///
/// # Errors
/// Returns the database's error.
pub async fn mark(pool: &PgPool, agent: Uuid, network: Uuid, seen: &[(String, i64)]) -> Result<()> {
    if seen.is_empty() {
        return Ok(());
    }
    let (names, seqs): (Vec<&str>, Vec<i64>) = seen.iter().map(|(n, s)| (n.as_str(), *s)).unzip();
    sqlx::query(
        "INSERT INTO thread_reads (agent_id, thread_id, seen_seq) \
         SELECT $1, t.id, max(x.seq) FROM unnest($3::text[], $4::bigint[]) AS x(name, seq) \
         JOIN threads t ON t.network_id = $2 AND t.name = x.name GROUP BY t.id \
         ON CONFLICT (agent_id, thread_id) \
         DO UPDATE SET seen_seq = GREATEST(thread_reads.seen_seq, EXCLUDED.seen_seq)",
    )
    .bind(agent)
    .bind(network)
    .bind(&names)
    .bind(&seqs)
    .execute(pool)
    .await?;
    Ok(())
}
