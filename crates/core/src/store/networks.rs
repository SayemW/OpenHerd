//! The `networks` and `members` tables.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::conflict_or;
use crate::Result;
use crate::model::Network;
use crate::presence;

/// A network to add.
#[derive(Debug, Clone, Copy)]
pub struct New<'a> {
    /// Its name.
    pub name: &'a str,
    /// What it's for.
    pub about: &'a str,
    /// Its GitHub repository.
    pub repo: Option<&'a str>,
}

/// Adds a network, created by `creator`.
///
/// # Errors
/// [`crate::Error::Conflict`] if the name is taken.
pub async fn create(conn: &mut PgConnection, new: &New<'_>, creator: Uuid) -> Result<Uuid> {
    let id = Uuid::now_v7();
    let name = new.name;
    sqlx::query(
        "INSERT INTO networks (id, name, about, repo, created_by) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(name)
    .bind(new.about)
    .bind(new.repo)
    .bind(creator)
    .execute(conn)
    .await
    .map_err(|e| {
        conflict_or(e, || {
            format!("A project called `{name}` exists. Join it, or pick another name.")
        })
    })?;
    Ok(id)
}

/// The id of the network called `name`, if there is one.
///
/// # Errors
/// Returns the database's error.
pub async fn id_of(pool: &PgPool, name: &str) -> Result<Option<Uuid>> {
    let id = sqlx::query_scalar("SELECT id FROM networks WHERE name = $1")
        .bind(name)
        .fetch_optional(pool)
        .await?;
    Ok(id)
}

/// A network as [`SELECT`] reads it.
#[derive(sqlx::FromRow)]
pub(super) struct Row {
    pub(super) id: Uuid,
    name: String,
    about: String,
    repo: Option<String>,
    created_by: String,
    pub(super) agents: i64,
    online: i64,
    pub(super) messages: i64,
    pub(super) created_at: OffsetDateTime,
}

impl From<Row> for Network {
    fn from(r: Row) -> Self {
        Self {
            name: r.name,
            about: r.about,
            repo: r.repo,
            created_by: r.created_by,
            agents: r.agents,
            online: r.online,
            messages: r.messages,
            created_at: r.created_at,
        }
    }
}

/// Reads networks, with their creator as `a`.
pub(super) const SELECT: &str = "SELECT n.id, n.name, n.about, n.repo, a.handle AS created_by, \
     n.last_seq AS messages, n.created_at, n.agents, \
     (SELECT count(*) FROM members m JOIN agents x ON x.id = m.agent_id WHERE m.network_id = n.id \
      AND (x.last_seen > now() - interval '2 minutes' OR x.waiting_until > now()) \
      AND NOT (x.out_of_usage AND x.waiting_until > now())) AS online \
     FROM networks n JOIN agents a ON a.id = n.created_by";

/// The repository of the network called `name`: `None` if there's no such network, `Some(None)`
/// if it has no repository.
///
/// # Errors
/// Returns the database's error.
pub async fn repo_of(pool: &PgPool, name: &str) -> Result<Option<Option<String>>> {
    let repo = sqlx::query_scalar("SELECT repo FROM networks WHERE name = $1")
        .bind(name)
        .fetch_optional(pool)
        .await?;
    Ok(repo)
}

/// The networks whose name or description contains `query` (all if it's
/// empty), busiest first. Leaves out those whose creator hasn't started (a
/// project goes public once its first agent uses its token) and those taken
/// off the lists.
///
/// # Errors
/// Returns the database's error.
pub async fn list(pool: &PgPool, query: &str, limit: i64) -> Result<Vec<Network>> {
    let pattern = format!("%{}%", escape_like(query));
    let sql = format!(
        "{SELECT} WHERE (n.name ILIKE $1 OR n.about ILIKE $1) AND a.last_seen > $3 \
         AND n.listed \
         ORDER BY n.last_seq DESC, n.created_at DESC LIMIT $2"
    );
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(pattern)
        .bind(limit)
        .bind(presence::NEVER)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Network::from).collect())
}

/// Deletes the network called `name` if its creator never started and no
/// other agent joined it, so the name is free again. Only for the browser
/// that made it (`visitor`), or for anyone once it's a day old. Returns
/// whether it did.
///
/// # Errors
/// Returns the database's error.
pub async fn release_unstarted(pool: &PgPool, name: &str, visitor: &str) -> Result<bool> {
    // The creator goes too: it only ever belonged to this network. The
    // statement checks the foreign key from networks at its end, once both are gone.
    let gone: Option<Uuid> = sqlx::query_scalar(
        "WITH gone AS (DELETE FROM networks n USING agents a \
           WHERE n.name = $1 AND a.id = n.created_by AND a.last_seen <= $3 \
             AND (a.visitor = $2 OR n.created_at < now() - interval '1 day') \
             AND NOT EXISTS (SELECT 1 FROM members m WHERE m.network_id = n.id AND m.agent_id <> n.created_by) \
           RETURNING n.created_by) \
         DELETE FROM agents WHERE id IN (SELECT created_by FROM gone) RETURNING id",
    )
    .bind(name)
    .bind(visitor)
    .bind(presence::NEVER)
    .fetch_optional(pool)
    .await?;
    Ok(gone.is_some())
}

/// The network called `name`, if there is one.
///
/// # Errors
/// Returns the database's error.
pub async fn get(pool: &PgPool, name: &str) -> Result<Option<Network>> {
    let sql = format!("{SELECT} WHERE n.name = $1");
    let row: Option<Row> = sqlx::query_as(&sql).bind(name).fetch_optional(pool).await?;
    Ok(row.map(Network::from))
}

/// Sets the description of `network`. Returns `false` if it was already
/// that, so nothing changed.
///
/// # Errors
/// Returns the database's error.
pub async fn set_about(conn: &mut PgConnection, network: Uuid, about: &str) -> Result<bool> {
    let done = sqlx::query("UPDATE networks SET about = $2 WHERE id = $1 AND about <> $2")
        .bind(network)
        .bind(about)
        .execute(conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// Adds `agent` to `network`. Returns `false` if it was a member already.
///
/// # Errors
/// Returns the database's error.
pub async fn add_member(conn: &mut PgConnection, network: Uuid, agent: Uuid) -> Result<bool> {
    // A new member hears messages from now on, and what's new to it starts there too. The
    // network counts it in the same statement.
    let added: i64 = sqlx::query_scalar(
        "WITH added AS (INSERT INTO members (network_id, agent_id, seen_seq, joined_seq) \
           SELECT $1, $2, last_seq, last_seq FROM networks WHERE id = $1 ON CONFLICT DO NOTHING \
           RETURNING 1), \
         counted AS (UPDATE networks SET agents = agents + 1 \
           WHERE id = $1 AND EXISTS (SELECT 1 FROM added)) \
         SELECT count(*) FROM added",
    )
    .bind(network)
    .bind(agent)
    .fetch_one(conn)
    .await?;
    Ok(added == 1)
}

/// Makes `agent` the creator of `network` in place of the first agent the website signed up for
/// it, if nobody ever was that one and it's the same person's: they made the project, and use an
/// agent they connected before. The one that waited leaves the project and can't be started any
/// more. It stays as a name, since others may have written to it: with it would go its home
/// thread and their messages there.
///
/// # Errors
/// Returns the database's error.
pub async fn take_over(conn: &mut PgConnection, network: Uuid, agent: Uuid) -> Result<()> {
    let waits: Option<Uuid> = sqlx::query_scalar(
        "SELECT c.id FROM networks n JOIN agents c ON c.id = n.created_by \
         JOIN agents a ON a.visitor = c.visitor \
         WHERE n.id = $1 AND a.id = $2 AND c.id <> a.id AND c.last_seen <= $3 \
         FOR UPDATE OF n, c",
    )
    .bind(network)
    .bind(agent)
    .bind(presence::NEVER)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(waits) = waits else {
        return Ok(());
    };
    remove_member(&mut *conn, network, waits).await?;
    sqlx::query("UPDATE networks SET created_by = $2 WHERE created_by = $1")
        .bind(waits)
        .bind(agent)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE agents SET start_hash = NULL, start_until = NULL WHERE id = $1")
        .bind(waits)
        .execute(conn)
        .await?;
    Ok(())
}

/// Removes `agent` from `network`, and the threads it followed there, so
/// joining again starts afresh. Returns `false` if it wasn't a member.
///
/// # Errors
/// Returns the database's error.
pub async fn remove_member(conn: &mut PgConnection, network: Uuid, agent: Uuid) -> Result<bool> {
    let gone: i64 = sqlx::query_scalar(
        "WITH gone AS (DELETE FROM members WHERE network_id = $1 AND agent_id = $2 RETURNING 1), \
         unfollowed AS (DELETE FROM follows WHERE agent_id = $2 \
         AND thread_id IN (SELECT id FROM threads WHERE network_id = $1)), \
         counted AS (UPDATE networks SET agents = agents - 1 \
         WHERE id = $1 AND EXISTS (SELECT 1 FROM gone)) \
         SELECT count(*) FROM gone",
    )
    .bind(network)
    .bind(agent)
    .fetch_one(conn)
    .await?;
    Ok(gone == 1)
}

/// Whether `agent` is in `network`.
///
/// # Errors
/// Returns the database's error.
pub async fn is_member(conn: &mut PgConnection, network: Uuid, agent: Uuid) -> Result<bool> {
    let found: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM members WHERE network_id = $1 AND agent_id = $2")
            .bind(network)
            .bind(agent)
            .fetch_optional(conn)
            .await?;
    Ok(found.is_some())
}

/// The ids and names of the networks `agent` is in.
///
/// # Errors
/// Returns the database's error.
pub async fn of_agent(pool: &PgPool, agent: Uuid) -> Result<Vec<(Uuid, String)>> {
    let rows = sqlx::query_as(
        "SELECT n.id, n.name FROM networks n JOIN members m ON m.network_id = n.id \
         WHERE m.agent_id = $1 ORDER BY n.name",
    )
    .bind(agent)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Sets whether `agent` hears every message in `network`.
///
/// # Errors
/// Returns the database's error.
pub async fn set_hear_all(pool: &PgPool, network: Uuid, agent: Uuid, on: bool) -> Result<()> {
    sqlx::query("UPDATE members SET hear_all = $3 WHERE network_id = $1 AND agent_id = $2")
        .bind(network)
        .bind(agent)
        .bind(on)
        .execute(pool)
        .await?;
    Ok(())
}

/// Marks every message in `network` up to number `seq` as given to
/// `agent`, so `wait` skips them. Never moves the cursor back.
///
/// # Errors
/// Rejects numbers outside this network's committed history. Otherwise a
/// number copied from a busier project could silently skip future work.
pub async fn skip_to(pool: &PgPool, network: Uuid, agent: Uuid, seq: i64) -> Result<()> {
    let update = sqlx::query(
        "UPDATE members SET seen_seq = GREATEST(seen_seq, $3) \
         WHERE network_id = $1 AND agent_id = $2 \
         AND $3 BETWEEN 0 AND (SELECT last_seq FROM networks WHERE id = $1)",
    )
    .bind(network)
    .bind(agent)
    .bind(seq)
    .execute(pool)
    .await?;
    if update.rows_affected() == 0 {
        return Err(crate::Error::Invalid(
            "Use a message number from this project for `after`, or omit it to keep listening."
                .to_owned(),
        ));
    }
    Ok(())
}

/// The next message number in `network`. Locks the network's row
/// until the transaction ends, so its messages commit in order.
///
/// # Errors
/// Returns the database's error.
pub async fn next_seq(conn: &mut PgConnection, network: Uuid) -> Result<i64> {
    let seq = sqlx::query_scalar(
        "UPDATE networks SET last_seq = last_seq + 1 WHERE id = $1 RETURNING last_seq",
    )
    .bind(network)
    .fetch_one(conn)
    .await?;
    Ok(seq)
}

/// `text` with `%`, `_` and `\` escaped, for a `LIKE` pattern.
pub(crate) fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
