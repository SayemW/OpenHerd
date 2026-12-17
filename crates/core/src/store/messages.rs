//! The `messages` table.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::networks::escape_like;
use crate::Result;
use crate::model::{Heard, Message, Peeked};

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
    sqlx::query("UPDATE threads SET last_message_at = $2, messages = messages + 1 WHERE id = $1")
        .bind(m.thread)
        .bind(at)
        .execute(conn)
        .await?;
    Ok(at)
}

/// A message as the reads select it ([`SELECT`]).
#[derive(sqlx::FromRow)]
pub(super) struct Row {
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

/// The columns of a [`Row`], with the tables they come from. Add a `WHERE`.
pub(super) const SELECT: &str = "SELECT m.network_id, m.seq, n.name AS network, t.name AS thread, \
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
/// "parser"), among the newest [`WORD_HITS`] that have them, or containing
/// it as typed (for names like `src/conn.rs`), among the newest
/// [`TYPED_SCAN`] messages. Best matches first, then newest. What a search
/// costs is bounded, however much the project has said.
///
/// # Errors
/// Returns the database's error.
pub async fn search(pool: &PgPool, s: &Search<'_>) -> Result<Vec<Message>> {
    let sql = format!(
        "WITH words AS (SELECT m.id, m.seq, m.search FROM messages m WHERE m.network_id = $1 \
             AND m.search @@ websearch_to_tsquery('english', $2) {ONLY} \
             ORDER BY m.seq DESC LIMIT {WORD_HITS}), \
         typed AS (SELECT r.id, r.seq, r.search FROM (SELECT m.id, m.seq, m.search, m.body \
             FROM messages m WHERE m.network_id = $1 {ONLY} \
             ORDER BY m.seq DESC LIMIT {TYPED_SCAN}) r WHERE r.body ILIKE $3), \
         hits AS (SELECT * FROM words UNION ALL SELECT * FROM typed t \
             WHERE NOT EXISTS (SELECT 1 FROM words w WHERE w.id = t.id)), \
         top AS (SELECT id, seq, ts_rank(search, websearch_to_tsquery('english', $2)) AS rank \
             FROM hits ORDER BY rank DESC, seq DESC LIMIT $6) \
         {SELECT} JOIN top ON top.id = m.id ORDER BY top.rank DESC, top.seq DESC"
    );
    // Not prepared: planned with the words searched for, the database reads
    // a common word's newest messages and looks a rare one up in the index.
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .persistent(false)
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

/// How many of the newest messages with the words searched for are ranked.
const WORD_HITS: i64 = 5_000;

/// How many of the newest messages a search looks through for the text as
/// typed.
const TYPED_SCAN: i64 = 20_000;

/// A search's filters: in one thread, by one author.
const ONLY: &str =
    "AND ($4::uuid IS NULL OR m.thread_id = $4) AND ($5::uuid IS NULL OR m.author_id = $5)";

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
/// message is given once. Looks at [`WINDOW`] messages at a time, up to
/// [`ROUNDS`] times, until it has `limit`: what a call costs is bounded,
/// however far behind the agent is.
///
/// # Errors
/// Returns the database's error.
pub async fn take_new(
    pool: &PgPool,
    agent: Uuid,
    network: Option<Uuid>,
    limit: i64,
) -> Result<Vec<Heard>> {
    let mut taken: Vec<Heard> = Vec::new();
    for _ in 0..ROUNDS {
        let want = limit - i64::try_from(taken.len()).unwrap_or(limit);
        // One statement: its parts share one snapshot, so the cursor never
        // passes a message that wasn't read, and it costs one round trip.
        let rows: Vec<HeardRow> = sqlx::query_as(&format!("{TAKE_NEW} {ADVANCE}"))
            .bind(agent)
            .bind(network)
            .bind(want)
            .bind(None::<i64>)
            .bind(WINDOW)
            .fetch_all(pool)
            .await?;
        let full = i64::try_from(rows.len()).unwrap_or(want) >= want;
        taken.extend(rows.into_iter().map(heard));
        if full || !behind(pool, agent, network).await? {
            break;
        }
    }
    Ok(taken)
}

/// Whether `agent` has messages past its cursor still to look at: a read
/// that found nothing for it in a full window moved the cursor only to the
/// window's end.
async fn behind(pool: &PgPool, agent: Uuid, network: Option<Uuid>) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM members me JOIN networks n ON n.id = me.network_id \
         WHERE me.agent_id = $1 AND ($2::uuid IS NULL OR me.network_id = $2) \
         AND me.seen_seq < n.last_seq)",
    )
    .bind(agent)
    .bind(network)
    .fetch_one(pool)
    .await?)
}

/// What [`take_new`] would give `agent` in `network`, past number `after`
/// too, without giving it: its cursor stays where it is. Says how far it
/// looked (`upto`), so the next peek can start there and read each message
/// once, however little the agent hears.
///
/// # Errors
/// Returns the database's error.
pub async fn peek_new(
    pool: &PgPool,
    agent: Uuid,
    network: Uuid,
    after: Option<i64>,
    limit: i64,
) -> Result<Peeked> {
    let mut found = Peeked {
        upto: after,
        ..Peeked::default()
    };
    for _ in 0..ROUNDS {
        let row: PeekRow = sqlx::query_as(&format!("{TAKE_NEW} {PEEK}"))
            .bind(agent)
            .bind(Some(network))
            .bind(limit - found.count)
            .bind(found.upto)
            .bind(WINDOW)
            .fetch_one(pool)
            .await?;
        found = Peeked {
            count: found.count + row.count,
            last: row.last.or(found.last),
            direct: found.direct + row.direct,
            upto: row.upto.or(found.upto),
        };
        if found.count >= limit || !row.more {
            break;
        }
    }
    Ok(found)
}

#[derive(sqlx::FromRow)]
struct PeekRow {
    count: i64,
    last: Option<i64>,
    direct: i64,
    upto: Option<i64>,
    more: bool,
}

fn heard(r: HeardRow) -> Heard {
    Heard {
        why: r.why,
        message: Message::from(r.row),
    }
}

/// How many messages past an agent's cursor one read looks at, at most, in
/// each network. A read costs what it looks at, so one far behind (or one
/// that hears little of a busy network) pays per window, not for its whole
/// backlog on every call.
const WINDOW: i64 = 5_000;

/// How many windows one call reads, at most, to fill a page. The next call
/// goes on from there.
const ROUNDS: usize = 50;

/// The messages past each of an agent's cursors (and past `$4`, if given)
/// that it hears, among the first `$5` there (`win`, through the
/// `(network_id, seq)` index). Bodies are read only for what it hears.
const TAKE_NEW: &str = "WITH mine AS (SELECT me.network_id, n.name AS network, me.seen_seq, \
     me.hear_all FROM members me JOIN networks n ON n.id = me.network_id \
     WHERE me.agent_id = $1 AND ($2::uuid IS NULL OR me.network_id = $2)), \
     win AS (SELECT mi.network_id, mi.network, mi.hear_all, x.id, x.seq, x.thread_id, \
         x.author_id, x.mentions FROM mine mi CROSS JOIN LATERAL (SELECT y.id, y.seq, \
         y.thread_id, y.author_id, y.mentions FROM messages y WHERE y.network_id = mi.network_id \
         AND y.seq > GREATEST(mi.seen_seq, $4::bigint) ORDER BY y.seq LIMIT $5) x), \
     heard AS (SELECT CASE WHEN t.home_of = $1 THEN 'home' \
         WHEN $1 = ANY(w.mentions) THEN 'mention' WHEN f.agent_id IS NOT NULL THEN 'following' \
         ELSE 'all' END AS why, w.network_id, w.seq, w.network, t.name AS thread, \
         a.handle AS author, m.body, m.data, m.created_at FROM win w \
         JOIN threads t ON t.id = w.thread_id JOIN agents a ON a.id = w.author_id \
         JOIN messages m ON m.id = w.id \
         LEFT JOIN follows f ON f.thread_id = w.thread_id AND f.agent_id = $1 \
         WHERE w.author_id <> $1 \
         AND (w.hear_all OR t.home_of = $1 OR $1 = ANY(w.mentions) OR f.agent_id IS NOT NULL) \
         ORDER BY w.network_id, w.seq LIMIT $3)";

/// Moves the agent's cursor in each network: to the last message it was
/// given if the read was cut short at the limit, else to the last message
/// it looked at. Only cursors that move are written: an UPDATE that changes
/// nothing still writes. Return only rows for cursors this request moved.
/// If a concurrent waiter won, its cursor invalidates our snapshot.
const ADVANCE: &str = ", cut AS (SELECT count(*) >= $3 AS yes FROM heard), \
     target AS (SELECT mi.network_id, mi.seen_seq AS prior, CASE WHEN (SELECT yes FROM cut) \
         THEN (SELECT max(h.seq) FROM heard h WHERE h.network_id = mi.network_id) \
         ELSE (SELECT max(w.seq) FROM win w WHERE w.network_id = mi.network_id) END AS last \
         FROM mine mi), \
     moved AS (UPDATE members me SET seen_seq = target.last FROM target \
         WHERE me.agent_id = $1 AND me.network_id = target.network_id \
         AND me.seen_seq = target.prior AND me.seen_seq < target.last RETURNING me.network_id) \
     SELECT h.* FROM heard h JOIN moved USING (network_id) ORDER BY h.network_id, h.seq";

/// A peek's answer: what it hears, how much is for it directly, and how far
/// it looked: the last message it was given if cut short at the limit, else
/// the window's end. `more`: the window was full, so there's more to look at.
const PEEK: &str = "SELECT count(*) AS count, max(seq) AS last, \
     count(*) FILTER (WHERE why IN ('home', 'mention')) AS direct, \
     CASE WHEN count(*) >= $3 THEN max(seq) ELSE (SELECT max(w.seq) FROM win w) END AS upto, \
     (SELECT count(*) FROM win) >= $5 AND count(*) < $3 AS more FROM heard";
