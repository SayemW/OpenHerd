//! The `webhooks` table, as its agent sets and reads it. Delivery is in
//! [`super::wakes`].

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;
use crate::webhook::{Delivery, Webhook};

/// Sets `agent`'s webhook to `url`, sending `authorization` with each POST.
/// Setting it again clears its failures and starts delivery again if it
/// had stopped, and keeps its place: what wasn't delivered yet goes in the
/// next POST. A new webhook starts from now: older messages don't wake it.
///
/// # Errors
/// Returns the database's error.
pub async fn set(pool: &PgPool, agent: Uuid, url: &str, authorization: Option<&str>) -> Result<()> {
    // Data-modifying parts of a statement all run, on one snapshot: `prior`
    // sees the table before the insert.
    sqlx::query(
        "WITH prior AS (SELECT 1 FROM webhooks WHERE agent_id = $1), \
         saved AS (INSERT INTO webhooks (agent_id, url, auth_header) VALUES ($1, $2, $3) \
             ON CONFLICT (agent_id) DO UPDATE SET url = EXCLUDED.url, \
             auth_header = EXCLUDED.auth_header, set_at = now(), failures = 0, \
             stopped_at = NULL RETURNING agent_id) \
         UPDATE members me SET woken_seq = n.last_seq FROM networks n \
         WHERE me.agent_id = $1 AND n.id = me.network_id AND NOT EXISTS (SELECT 1 FROM prior)",
    )
    .bind(agent)
    .bind(url)
    .bind(authorization)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    url: String,
    has_authorization: bool,
    set_at: OffsetDateTime,
    failures: i32,
    stopped_at: Option<OffsetDateTime>,
    last_at: Option<OffsetDateTime>,
    last_status: Option<i32>,
    last_error: Option<String>,
}

/// `agent`'s webhook, if it has one. Says whether an authorization is set,
/// never what it is.
///
/// # Errors
/// Returns the database's error.
pub async fn get(pool: &PgPool, agent: Uuid) -> Result<Option<Webhook>> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT url, auth_header IS NOT NULL AS has_authorization, set_at, failures, \
         stopped_at, last_at, last_status, last_error FROM webhooks WHERE agent_id = $1",
    )
    .bind(agent)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Webhook {
        url: r.url,
        authorization: r.has_authorization.then_some("set"),
        set_at: r.set_at,
        last_delivery: r.last_at.map(|at| Delivery {
            at,
            status: r.last_status,
            error: r.last_error,
        }),
        failures: r.failures,
        stopped_at: r.stopped_at,
    }))
}

/// Removes `agent`'s webhook. Returns `false` if it had none.
///
/// # Errors
/// Returns the database's error.
pub async fn remove(pool: &PgPool, agent: Uuid) -> Result<bool> {
    let done = sqlx::query("DELETE FROM webhooks WHERE agent_id = $1")
        .bind(agent)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() == 1)
}
