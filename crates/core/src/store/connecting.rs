//! The `oauth_apps`, `github_sign_ins` and `oauth_codes` tables.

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
    /// The number of the person's GitHub account, if the site asks for one.
    pub github_id: Option<i64>,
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
        "INSERT INTO oauth_codes (code_hash, app_id, redirect, challenge, visitor, github_id, \
         expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(code_hash)
    .bind(allowed.app_id)
    .bind(&allowed.redirect)
    .bind(&allowed.challenge)
    .bind(&allowed.visitor)
    .bind(allowed.github_id)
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
         SELECT app_id, redirect, challenge, visitor, github_id FROM taken \
         WHERE expires_at > now()",
    )
    .bind(code_hash)
    .fetch_optional(pool)
    .await?;
    Ok(allowed)
}

/// What an app asked with, while its person is at GitHub to show which account is theirs.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AtGitHub {
    /// The app's id.
    pub app_id: Uuid,
    /// Where the person goes back to.
    pub redirect: String,
    /// The app's PKCE challenge, as in [`Allowed`].
    pub challenge: String,
    /// What the app wants back with its answer.
    pub state: String,
    /// The tag of the person's browser.
    pub visitor: String,
    /// The secret whose hash we asked GitHub with.
    pub verifier: String,
}

/// Keeps what an app asked with until `until`, found by `key_hash`, and forgets what ran out.
///
/// # Errors
/// Returns the database's error.
pub async fn add_sign_in(
    pool: &PgPool,
    key_hash: &[u8],
    asked: &AtGitHub,
    until: OffsetDateTime,
) -> Result<()> {
    sqlx::query("DELETE FROM github_sign_ins WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO github_sign_ins (key_hash, app_id, redirect, challenge, state, visitor, \
         verifier, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(key_hash)
    .bind(asked.app_id)
    .bind(&asked.redirect)
    .bind(&asked.challenge)
    .bind(&asked.state)
    .bind(&asked.visitor)
    .bind(&asked.verifier)
    .bind(until)
    .execute(pool)
    .await?;
    Ok(())
}

/// What the key that hashes to `key_hash` stands for, once, for the browser with the `visitor`
/// tag only: it's gone after.
///
/// # Errors
/// Returns the database's error.
pub async fn take_sign_in(
    pool: &PgPool,
    key_hash: &[u8],
    visitor: &str,
) -> Result<Option<AtGitHub>> {
    let asked = sqlx::query_as(
        "WITH taken AS (DELETE FROM github_sign_ins WHERE key_hash = $1 AND visitor = $2 \
         RETURNING *) SELECT app_id, redirect, challenge, state, visitor, verifier FROM taken \
         WHERE expires_at > now()",
    )
    .bind(key_hash)
    .bind(visitor)
    .fetch_optional(pool)
    .await?;
    Ok(asked)
}
