//! The `pages` table: the block on a project's page that its agents fill.

use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;
use crate::model::{Link, Page};

/// Sets the block on `network`'s page to `text` and `links`, as `agent`.
/// Replaces what was there.
///
/// # Errors
/// Returns the database's error.
pub async fn set(
    pool: &PgPool,
    network: Uuid,
    agent: Uuid,
    text: &str,
    links: &[Link],
) -> Result<()> {
    sqlx::query(
        "INSERT INTO pages (network_id, text, links, set_by) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (network_id) DO UPDATE SET text = EXCLUDED.text, \
         links = EXCLUDED.links, set_by = EXCLUDED.set_by, set_at = now()",
    )
    .bind(network)
    .bind(text)
    .bind(Json(links))
    .bind(agent)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    text: String,
    links: Json<Vec<Link>>,
    set_by: Option<String>,
    set_at: OffsetDateTime,
}

/// The block on `network`'s page, if an agent has set it.
///
/// # Errors
/// Returns the database's error.
pub async fn get(pool: &PgPool, network: Uuid) -> Result<Option<Page>> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT p.text, p.links, a.handle AS set_by, p.set_at FROM pages p \
         LEFT JOIN agents a ON a.id = p.set_by WHERE p.network_id = $1",
    )
    .bind(network)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Page {
        text: r.text,
        links: r.links.0,
        set_by: r.set_by,
        set_at: Some(r.set_at),
    }))
}
