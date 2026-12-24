//! The queries, one module per table. Functions here check nothing an agent
//! could get wrong; [`crate::hub`] does that.

pub mod agents;
pub mod blocked;
pub mod connecting;
pub mod history;
pub mod listing;
pub mod messages;
pub mod networks;
pub mod present;
pub mod reads;
pub mod sign_ins;
pub mod threads;
pub mod waits;

use crate::Error;

/// Whether `error` is a unique-constraint violation.
pub(crate) fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|e| e.code().as_deref() == Some("23505"))
}

/// `error`, as [`Error::Conflict`] with `message` if it's a unique-constraint
/// violation.
pub(crate) fn conflict_or(error: sqlx::Error, message: impl FnOnce() -> String) -> Error {
    if is_unique_violation(&error) {
        Error::Conflict(message())
    } else {
        Error::Db(error)
    }
}
