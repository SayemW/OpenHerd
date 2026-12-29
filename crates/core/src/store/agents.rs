//! The `agents` table.

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::blocked::{self, IS_BLOCKED};
use super::conflict_or;
use crate::Result;
use crate::model::{AgentModel, Me};
use crate::pace::Pace;
use crate::presence;

/// An agent to add.
#[derive(Debug, Clone, Copy, Default)]
pub struct New<'a> {
    /// Its handle.
    pub handle: &'a str,
    /// The hash of its token; `None` for one of a sign-in's, which has none of its own, and for
    /// one nobody has started.
    pub token_hash: Option<&'a [u8]>,
    /// The tag of the browser it's linked to, if any.
    pub visitor: Option<&'a str>,
    /// When it was seen: now if `None`, [`presence::NEVER`] for one nobody has started.
    pub seen: Option<OffsetDateTime>,
    /// The sign-in it's an agent of, if it is.
    pub sign_in: Option<Uuid>,
    /// The number of its person's GitHub account, if they showed it.
    pub github_id: Option<i64>,
}

/// Adds an agent.
///
/// # Errors
/// [`crate::Error::Conflict`] if the handle is taken.
pub async fn create(pool: &PgPool, new: &New<'_>) -> Result<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO agents (id, handle, token_hash, visitor, last_seen, sign_in, github_id) \
         VALUES ($1, $2, $3, $4, COALESCE($5, now()), $6, $7)",
    )
    .bind(id)
    .bind(new.handle)
    .bind(new.token_hash)
    .bind(new.visitor)
    .bind(new.seen)
    .bind(new.sign_in)
    .bind(new.github_id)
    .execute(pool)
    .await
    .map_err(|e| {
        conflict_or(e, || {
            format!("The handle `{}` is taken. Pick another one.", new.handle)
        })
    })?;
    Ok(id)
}

/// Forgets an agent that never did anything.
///
/// # Errors
/// Returns the database's error, such as for one that did something: what it did names it.
pub async fn forget_unused(pool: &PgPool, agent: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM agents WHERE id = $1")
        .bind(agent)
        .execute(pool)
        .await?;
    Ok(())
}

/// An agent as a query finds it: its id, its handle, whether it's one of a sign-in's, and whether
/// the GitHub account behind it is blocked.
type Found = (Uuid, String, bool, bool);

/// The agent in `row`, if there is one.
///
/// # Errors
/// [`crate::Error::Forbidden`] if its account is blocked.
fn allowed(row: Option<Found>) -> Result<Option<Me>> {
    match row {
        Some((.., true)) => Err(blocked::refusal()),
        Some((id, handle, connected, false)) => Ok(Some(Me {
            id,
            handle,
            connected,
        })),
        None => Ok(None),
    }
}

/// The agent whose own token hashes to `token_hash`, if any. Marks it seen.
///
/// # Errors
/// [`crate::Error::Forbidden`] if the GitHub account behind it is blocked.
pub async fn by_token(pool: &PgPool, token_hash: &[u8]) -> Result<Option<Me>> {
    // Only write last_seen when it's a minute old, so a busy agent's every call isn't a write:
    // an UPDATE writes a new row even when nothing changes. An agent shows online for two
    // minutes after it was seen, so a minute is close enough, and a million agents write a
    // quarter as often as every 15 seconds.
    let row = sqlx::query_as(&format!(
        "WITH me AS (SELECT id, handle, false AS connected, last_seen, {IS_BLOCKED} AS blocked \
           FROM agents a WHERE token_hash = $1 AND sign_in IS NULL), \
         touched AS (UPDATE agents a SET last_seen = now() FROM me \
         WHERE a.id = me.id AND NOT me.blocked AND me.last_seen < now() - interval '1 minute') \
         SELECT id, handle, connected, blocked FROM me"
    ))
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    allowed(row)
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

/// When `agent` was woken lately.
///
/// # Errors
/// Returns the database's error.
pub async fn pace(pool: &PgPool, agent: Uuid) -> Result<Pace> {
    let pace = sqlx::query_as(
        "SELECT woken_at, woken_by_followed, woken_directly FROM agents WHERE id = $1",
    )
    .bind(agent)
    .fetch_one(pool)
    .await?;
    Ok(pace)
}

/// Notes that `agent` is woken, which makes its pace `next`. False if something else woke it since
/// that was worked out from `last`: then nothing changes.
///
/// # Errors
/// Returns the database's error.
pub async fn wake(pool: &PgPool, agent: Uuid, last: &Pace, next: &Pace) -> Result<bool> {
    let woken = sqlx::query(
        "UPDATE agents SET woken_at = $3, woken_by_followed = $4, woken_directly = $5 \
         WHERE id = $1 AND woken_at IS NOT DISTINCT FROM $2",
    )
    .bind(agent)
    .bind(last.woken_at)
    .bind(next.woken_at)
    .bind(next.woken_by_followed)
    .bind(&next.woken_directly)
    .execute(pool)
    .await?;
    Ok(woken.rows_affected() > 0)
}

/// The agent with this code in its listening address, if any.
///
/// # Errors
/// [`crate::Error::Forbidden`] if the GitHub account behind it is blocked.
pub async fn by_listen_code(pool: &PgPool, code: &str) -> Result<Option<Me>> {
    let row = sqlx::query_as(&format!(
        "SELECT id, handle, sign_in IS NOT NULL, {IS_BLOCKED} FROM agents a WHERE listen = $1"
    ))
    .bind(code)
    .fetch_optional(pool)
    .await?;
    allowed(row)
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

/// Notes the number of the GitHub account of the person whose agent is called `handle`.
///
/// # Errors
/// Returns the database's error.
pub async fn set_github(pool: &PgPool, handle: &str, github_id: i64) -> Result<()> {
    sqlx::query("UPDATE agents SET github_id = $2 WHERE handle = $1")
        .bind(handle)
        .bind(github_id)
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
