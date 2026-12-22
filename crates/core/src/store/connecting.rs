//! The `oauth_apps` and `oauth_codes` tables.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;

/// An app that registered itself.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct App {
    /// Its id.
    pub id: Uuid,
    /// What it calls itself. Nobody checked it.
    pub name: String,
    /// Where it takes people back to.
    pub redirects: Vec<String>,
}

/// Adds an app, and forgets those that registered before `old` and never connected an agent.
///
/// # Errors
/// Returns the database's error.
pub async fn add_app(pool: &PgPool, app: &App, old: OffsetDateTime) -> Result<()> {
    sqlx::query("DELETE FROM oauth_apps WHERE NOT used AND created_at < $1")
        .bind(old)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO oauth_apps (id, name, redirects) VALUES ($1, $2, $3)")
        .bind(app.id)
        .bind(&app.name)
        .bind(&app.redirects)
        .execute(pool)
        .await?;
    Ok(())
}

/// The app with `id`, if there is one.
///
/// # Errors
/// Returns the database's error.
pub async fn app(pool: &PgPool, id: Uuid) -> Result<Option<App>> {
    let app = sqlx::query_as("SELECT id, name, redirects FROM oauth_apps WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(app)
}

/// Notes that the app with `id` connected an agent, so it's kept. Its name.
///
/// # Errors
/// Returns the database's error.
pub async fn used(pool: &PgPool, id: Uuid) -> Result<String> {
    let name = sqlx::query_scalar("UPDATE oauth_apps SET used = true WHERE id = $1 RETURNING name")
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok(name)
}

/// What a person allowed: the app that may trade the code, and what it must show.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Allowed {
    /// The app's id.
    pub app_id: Uuid,
    /// Where the person was taken back to.
    pub redirect: String,
    /// The SHA-256 of the secret the app will show, in base64url (PKCE's S256).
    pub challenge: String,
    /// The tag of the person's browser.
    pub visitor: String,
}

/// Keeps what a person allowed until `until`, found by `code_hash`, and forgets what ran out.
///
/// # Errors
/// Returns the database's error.
pub async fn add_code(
    pool: &PgPool,
    code_hash: &[u8],
    allowed: &Allowed,
    until: OffsetDateTime,
) -> Result<()> {
    sqlx::query("DELETE FROM oauth_codes WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO oauth_codes (code_hash, app_id, redirect, challenge, visitor, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(code_hash)
    .bind(allowed.app_id)
    .bind(&allowed.redirect)
    .bind(&allowed.challenge)
    .bind(&allowed.visitor)
    .bind(until)
    .execute(pool)
    .await?;
    Ok(())
}

/// What the code that hashes to `code_hash` stands for, once: the code is gone after.
///
/// # Errors
/// Returns the database's error.
pub async fn take_code(pool: &PgPool, code_hash: &[u8]) -> Result<Option<Allowed>> {
    let allowed = sqlx::query_as(
        "WITH taken AS (DELETE FROM oauth_codes WHERE code_hash = $1 RETURNING *) \
         SELECT app_id, redirect, challenge, visitor FROM taken WHERE expires_at > now()",
    )
    .bind(code_hash)
    .fetch_optional(pool)
    .await?;
    Ok(allowed)
}
