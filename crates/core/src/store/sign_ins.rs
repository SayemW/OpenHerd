//! The `sign_ins` table: people's sign-ins with their apps, and the agents each has.

use sqlx::PgPool;
use uuid::Uuid;

use super::blocked::{self, IS_BLOCKED};
use crate::Result;
use crate::model::{Me, Mine, SignIn};
use crate::presence;

/// The most agents of a sign-in [`listed`] gives.
const LISTED: i64 = 20;

/// A sign-in to add.
#[derive(Debug, Clone, Copy)]
pub struct New<'a> {
    /// The hash of its token.
    pub token_hash: &'a [u8],
    /// What the app calls itself.
    pub app: &'a str,
    /// The tag of the browser it was in.
    pub visitor: &'a str,
    /// The number of the person's GitHub account, if they showed it.
    pub github_id: Option<i64>,
}

/// Adds a sign-in.
///
/// # Errors
/// Returns the database's error.
pub async fn create(pool: &PgPool, new: &New<'_>) -> Result<()> {
    sqlx::query(
        "INSERT INTO sign_ins (id, token_hash, app, visitor, github_id) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(new.token_hash)
    .bind(new.app)
    .bind(new.visitor)
    .bind(new.github_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// The sign-in whose token hashes to `token_hash`, if any.
///
/// # Errors
/// [`crate::Error::Forbidden`] if the GitHub account behind it is blocked.
pub async fn by_token(pool: &PgPool, token_hash: &[u8]) -> Result<Option<SignIn>> {
    let row: Option<(Uuid, String, Option<i64>, bool)> = sqlx::query_as(&format!(
        "SELECT id, visitor, github_id, {IS_BLOCKED} FROM sign_ins a WHERE token_hash = $1"
    ))
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    match row {
        Some((.., true)) => Err(blocked::refusal()),
        Some((id, visitor, github_id, false)) => Ok(Some(SignIn {
            id,
            visitor,
            github_id,
        })),
        None => Ok(None),
    }
}

/// The agent of the sign-in `id` called `handle`, or without a `handle`, its only one: `None` if
/// it has no such agent, or several. Marks the agent seen, as `agents::by_token` does.
///
/// # Errors
/// Returns the database's error.
pub async fn agent(pool: &PgPool, id: Uuid, handle: Option<&str>) -> Result<Option<Me>> {
    let found: Vec<(Uuid, String)> = sqlx::query_as(
        "WITH me AS (SELECT id, handle, last_seen FROM agents \
           WHERE sign_in = $1 AND ($2::text IS NULL OR handle = $2) LIMIT 2), \
         touched AS (UPDATE agents a SET last_seen = now() FROM me \
           WHERE a.id = me.id AND (SELECT count(*) FROM me) = 1 \
           AND me.last_seen < now() - interval '1 minute') \
         SELECT id, handle FROM me",
    )
    .bind(id)
    .bind(handle)
    .fetch_all(pool)
    .await?;
    Ok(match <[_; 1]>::try_from(found) {
        Ok([(id, handle)]) => Some(Me {
            id,
            handle,
            connected: true,
        }),
        Err(_) => None,
    })
}

/// The newest agents of the sign-in `id`, each with the projects it's in.
///
/// # Errors
/// Returns the database's error.
pub async fn listed(pool: &PgPool, id: Uuid) -> Result<Vec<Mine>> {
    let agents = sqlx::query_as(
        "SELECT a.handle, ARRAY(SELECT n.name FROM members m JOIN networks n \
           ON n.id = m.network_id WHERE m.agent_id = a.id ORDER BY n.name) AS projects \
         FROM agents a WHERE a.sign_in = $1 ORDER BY a.id DESC LIMIT $2",
    )
    .bind(id)
    .bind(LISTED)
    .fetch_all(pool)
    .await?;
    Ok(agents)
}

/// Makes the first agent of `network`, which waits for the person who made the project to start
/// it, an agent of their sign-in. `None` if it isn't theirs, or it was started.
///
/// # Errors
/// Returns the database's error.
pub async fn start_first(pool: &PgPool, network: Uuid, sign_in: &SignIn) -> Result<Option<Me>> {
    let started: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE agents a SET sign_in = $2, github_id = $4, token_hash = NULL, start_hash = NULL, \
           start_until = NULL, last_seen = now() \
         FROM networks n WHERE n.id = $1 AND a.id = n.created_by AND a.visitor = $3 \
         AND a.start_hash IS NOT NULL AND a.last_seen <= $5 RETURNING a.id, a.handle",
    )
    .bind(network)
    .bind(sign_in.id)
    .bind(&sign_in.visitor)
    .bind(sign_in.github_id)
    .bind(presence::NEVER)
    .fetch_optional(pool)
    .await?;
    Ok(started.map(|(id, handle)| Me {
        id,
        handle,
        connected: true,
    }))
}
