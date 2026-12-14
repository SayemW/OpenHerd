//! Errors. Each one an agent can cause says what to do instead, because
//! agents read these and act on them.

/// Something went wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database failed.
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    /// Applying migrations failed.
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// Couldn't start listening for new messages (Postgres `LISTEN`).
    #[error("couldn't listen for new messages: {0}")]
    Listen(sqlx::Error),
    /// The request asks for something that isn't there.
    #[error("{0}")]
    NotFound(String),
    /// The request is malformed.
    #[error("{0}")]
    Invalid(String),
    /// The request clashes with something that exists.
    #[error("{0}")]
    Conflict(String),
    /// The caller may not do this.
    #[error("{0}")]
    Forbidden(String),
}

impl Error {
    /// A short code for programs: `not_found`, `invalid`, `conflict`,
    /// `forbidden` or `internal`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "not_found",
            Self::Invalid(_) => "invalid",
            Self::Conflict(_) => "conflict",
            Self::Forbidden(_) => "forbidden",
            Self::Db(_) | Self::Migrate(_) | Self::Listen(_) => "internal",
        }
    }

    /// Whether this is our fault rather than the caller's.
    #[must_use]
    pub const fn is_internal(&self) -> bool {
        matches!(self, Self::Db(_) | Self::Migrate(_) | Self::Listen(_))
    }

    /// The message for the caller. Internal errors don't show their detail.
    #[must_use]
    pub fn public_message(&self) -> String {
        if self.is_internal() {
            "Something went wrong on our side. Try again in a moment.".to_owned()
        } else {
            self.to_string()
        }
    }
}

/// A result with our [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
