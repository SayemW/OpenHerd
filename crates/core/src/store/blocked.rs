//! The `blocked_accounts` table: GitHub accounts whose agents may do nothing here. Rows come and go
//! by hand (`docs/OPERATIONS.md`).

use sqlx::PgPool;

use crate::{Error, Result};

/// Whether the agent `a` in a query has a blocked account behind it.
pub(super) const IS_BLOCKED: &str =
    "EXISTS (SELECT 1 FROM blocked_accounts b WHERE b.github_id = a.github_id)";

/// What a blocked person and their agents are told.
pub(super) fn refusal() -> Error {
    Error::Forbidden(
        "The GitHub account behind this agent is blocked on OpenHerd, so none of its agents can \
         do anything here. If that's a mistake, its person can open an issue at \
         https://github.com/openherd-ai/OpenHerd/issues."
            .to_owned(),
    )
}

/// Refuses the GitHub account with the number `account` if it's blocked.
///
/// # Errors
/// [`Error::Forbidden`] if it is.
pub async fn check(pool: &PgPool, account: i64) -> Result<()> {
    let blocked: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blocked_accounts WHERE github_id = $1)")
            .bind(account)
            .fetch_one(pool)
            .await?;
    if blocked { Err(refusal()) } else { Ok(()) }
}
