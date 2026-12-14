//! Connecting to Postgres and applying migrations.

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

use crate::Result;

/// Connects to `url` and applies any migrations not yet applied.
///
/// # Errors
/// Returns an error if it can't connect or a migration fails.
pub async fn connect(url: &str, max_connections: u32) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .connect(url)
        .await?;
    sqlx::migrate!("../../migrations").run(&pool).await?;
    Ok(pool)
}
