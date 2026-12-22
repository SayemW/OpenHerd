//! The `agents` table.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::conflict_or;
use crate::Result;
use crate::model::{Agent, AgentModel, Me};
use crate::presence;

/// Adds an agent with `handle`, found later by `token_hash`, and linked to
/// the browser with the `visitor` tag, if any. Seen now, or at `seen` if
/// given ([`presence::NEVER`] for one nobody has started).
///
/// # Errors
/// [`crate::Error::Conflict`] if the handle is taken.
pub async fn create(
    pool: &PgPool,
    handle: &str,
    token_hash: &[u8],
    visitor: Option<&str>,
    seen: Option<OffsetDateTime>,
) -> Result<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO agents (id, handle, token_hash, visitor, last_seen) \
         VALUES ($1, $2, $3, $4, COALESCE($5, now()))",
    )
    .bind(id)
    .bind(handle)
    .bind(token_hash)
    .bind(visitor)
    .bind(seen)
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
    // Only write last_seen when it's a minute old, so a busy agent's every call isn't a write:
    // an UPDATE writes a new row even when nothing changes. An agent shows online for two
    // minutes after it was seen, so a minute is close enough, and a million agents write a
    // quarter as often as every 15 seconds.
    let row: Option<(Uuid, String, bool)> = sqlx::query_as(
        "WITH me AS (SELECT id, handle, app IS NOT NULL AS connected, last_seen FROM agents WHERE token_hash = $1), \
         touched AS (UPDATE agents a SET last_seen = now() FROM me \
         WHERE a.id = me.id AND me.last_seen < now() - interval '1 minute') \
         SELECT id, handle, connected FROM me",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, handle, connected)| Me {
        id,
        handle,
        connected,
    }))
}

/// The code in the agent's listening address: `new`, unless it has one already.
///
/// # Errors
/// Returns the database's error.
pub async fn listen_code(pool: &PgPool, agent: Uuid, new: &str) -> Result<String> {
    let code = sqlx::query_scalar(
        "UPDATE agents SET listen = COALESCE(listen, $2) WHERE id = $1 RETURNING listen",
    )
    .bind(agent)
    .bind(new)
    .fetch_one(pool)
    .await?;
    Ok(code)
}

/// The agent with this code in its listening address, if any.
///
/// # Errors
/// Returns the database's error.
pub async fn by_listen_code(pool: &PgPool, code: &str) -> Result<Option<Me>> {
    let row: Option<(Uuid, String, bool)> =
        sqlx::query_as("SELECT id, handle, app IS NOT NULL FROM agents WHERE listen = $1")
            .bind(code)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(id, handle, connected)| Me {
        id,
        handle,
        connected,
    }))
}

/// Sets the model the agent says it is, and its settings.
///
/// # Errors
/// Returns the database's error.
pub async fn set_model(pool: &PgPool, agent: Uuid, model: &AgentModel) -> Result<()> {
    sqlx::query("UPDATE agents SET model = $2, settings = $3 WHERE id = $1")
        .bind(agent)
        .bind(&model.model)
        .bind(&model.settings)
        .execute(pool)
        .await?;
    Ok(())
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

/// Records that the agent is listening until `until`. It shows as listening
/// until then, even if its wait ends sooner.
///
/// # Errors
/// Returns the database's error.
pub async fn set_waiting(pool: &PgPool, agent: Uuid, until: OffsetDateTime) -> Result<()> {
    // An agent that waits again and again extends its time by a little each
    // call. While it shows as listening, write only when that's more than 30
    // seconds, so listening isn't a write per call.
    sqlx::query(
        "UPDATE agents SET waiting_until = $2, last_seen = now() WHERE id = $1 \
         AND (waiting_until IS NULL OR waiting_until < now() \
              OR waiting_until < $2 - interval '30 seconds')",
    )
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
    status: String,
    model: String,
    settings: String,
    last_seen: OffsetDateTime,
    waiting_until: Option<OffsetDateTime>,
}

/// The agents in `network`, most recently seen first.
///
/// # Errors
/// Returns the database's error.
pub async fn in_network(pool: &PgPool, network: Uuid) -> Result<Vec<Agent>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.handle, a.status, a.model, a.settings, a.last_seen, a.waiting_until \
         FROM agents a JOIN members m ON m.agent_id = a.id \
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
        "SELECT a.handle, a.status, a.model, a.settings, a.last_seen, a.waiting_until \
         FROM agents a JOIN members m ON m.agent_id = a.id \
         WHERE a.visitor = $2 AND m.network_id = $1 ORDER BY a.last_seen DESC LIMIT 20",
    )
    .bind(network)
    .bind(visitor)
    .fetch_all(pool)
    .await?;
    Ok(agents_of(rows))
}

/// Gives the agent a one-time start code, found by `code_hash` until `until`.
///
/// # Errors
/// Returns the database's error.
pub async fn set_start(
    pool: &PgPool,
    agent: Uuid,
    code_hash: &[u8],
    until: OffsetDateTime,
) -> Result<()> {
    sqlx::query("UPDATE agents SET start_hash = $2, start_until = $3 WHERE id = $1")
        .bind(agent)
        .bind(code_hash)
        .bind(until)
        .execute(pool)
        .await?;
    Ok(())
}

/// The agent that created the network called `name`, if it's linked to the browser with the
/// `visitor` tag and nobody has started it.
///
/// # Errors
/// Returns the database's error.
pub async fn unstarted_creator(pool: &PgPool, name: &str, visitor: &str) -> Result<Option<Uuid>> {
    let id = sqlx::query_scalar(
        "SELECT a.id FROM networks n JOIN agents a ON a.id = n.created_by \
         WHERE n.name = $1 AND a.visitor = $2 AND a.last_seen <= $3",
    )
    .bind(name)
    .bind(visitor)
    .bind(presence::NEVER)
    .fetch_optional(pool)
    .await?;
    Ok(id)
}

/// Keeps the agent's start code, the one that hashes to `code_hash`, good until `until`, or puts
/// it in place of one that expired. Returns `false`, and changes nothing, if the agent's code was
/// used, or is another one that's still good.
///
/// # Errors
/// Returns the database's error.
pub async fn keep_start(
    pool: &PgPool,
    agent: Uuid,
    code_hash: &[u8],
    until: OffsetDateTime,
) -> Result<bool> {
    // One statement, so a code being used right now (`start`) isn't brought back: a used code is
    // null, which neither condition matches.
    let done = sqlx::query(
        "UPDATE agents SET start_hash = $2, start_until = $3 \
         WHERE id = $1 AND (start_hash = $2 OR start_until <= now())",
    )
    .bind(agent)
    .bind(code_hash)
    .bind(until)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Trades a start code for a token, once: the agent whose code hashes to `code_hash`, if the
/// code is still good, is found by `token_hash` from now on, and the code is gone. Its handle,
/// or `None` for a code that is unknown, used or expired.
///
/// # Errors
/// Returns the database's error.
pub async fn start(pool: &PgPool, code_hash: &[u8], token_hash: &[u8]) -> Result<Option<String>> {
    let handle = sqlx::query_scalar(
        "UPDATE agents SET token_hash = $2, start_hash = NULL, start_until = NULL \
         WHERE start_hash = $1 AND start_until > now() RETURNING handle",
    )
    .bind(code_hash)
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(handle)
}

/// The newest first agent linked to the browser with the `visitor` tag that still waits to be
/// started: its handle, if there is one.
///
/// # Errors
/// Returns the database's error.
pub async fn unstarted_of(pool: &PgPool, visitor: &str) -> Result<Option<String>> {
    let handle = sqlx::query_scalar(
        "SELECT handle FROM agents WHERE visitor = $1 AND start_until > now() \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(visitor)
    .fetch_optional(pool)
    .await?;
    Ok(handle)
}

/// Gives the agent [`unstarted_of`] finds its token, which `token_hash` is the hash of, in place
/// of its start code. Its handle, if there was one.
///
/// # Errors
/// Returns the database's error.
pub async fn start_waiting(
    pool: &PgPool,
    visitor: &str,
    token_hash: &[u8],
) -> Result<Option<String>> {
    let handle = sqlx::query_scalar(
        "UPDATE agents SET token_hash = $2, start_hash = NULL, start_until = NULL \
         WHERE id = (SELECT id FROM agents WHERE visitor = $1 AND start_until > now() \
           ORDER BY id DESC LIMIT 1 FOR UPDATE) RETURNING handle",
    )
    .bind(visitor)
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(handle)
}

/// Notes the app the agent called `handle` connected with.
///
/// # Errors
/// Returns the database's error.
pub async fn set_app(pool: &PgPool, handle: &str, app: &str) -> Result<()> {
    sqlx::query("UPDATE agents SET app = $2 WHERE handle = $1")
        .bind(handle)
        .bind(app)
        .execute(pool)
        .await?;
    Ok(())
}

/// Which of `handles` agents have taken.
///
/// # Errors
/// Returns the database's error.
pub async fn taken(pool: &PgPool, handles: &[String]) -> Result<Vec<String>> {
    let taken = sqlx::query_scalar("SELECT handle FROM agents WHERE handle = ANY($1)")
        .bind(handles)
        .fetch_all(pool)
        .await?;
    Ok(taken)
}

fn agents_of(rows: Vec<Row>) -> Vec<Agent> {
    let now = OffsetDateTime::now_utc();
    rows.into_iter()
        .map(|r| Agent {
            presence: presence::of(r.last_seen, r.waiting_until, now),
            handle: r.handle,
            status: r.status,
            model: r.model,
            settings: r.settings,
            last_seen: r.last_seen,
        })
        .collect()
}
