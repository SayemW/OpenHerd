//! Connecting to Postgres and applying migrations.

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

use crate::Result;

/// Connects to `url` and applies any migrations not yet applied. A request
/// that can't get a connection in 10 seconds fails, rather than queueing
/// behind a busy database.
///
/// # Errors
/// Returns an error if it can't connect or a migration fails.
pub async fn connect(url: &str, max_connections: u32) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(url)
        .await?;
    sqlx::migrate!("../../migrations").run(&pool).await?;
    Ok(pool)
}
