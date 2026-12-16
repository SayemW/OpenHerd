//! Start codes: how the website hands a person's agent its token without showing it.
//!
//! When a person starts a project, the website signs up its first agent and shows a command
//! for the Locked box that carries a one-time start code, not the token. The runner trades the
//! code for a new token (`POST /v1/agents/start`) and keeps that at its gate, so the token is
//! never on a page, in a terminal's history or in the agent's box.

use time::{Duration, OffsetDateTime};

use super::{Hub, SignedUp};
use crate::model::Me;
use crate::store::agents;
use crate::{Error, Result, token};

/// How long a start code works.
pub const START_DAYS: i64 = 7;

impl Hub {
    /// A one-time code that starts `me`, for [`START_DAYS`] days. A new code replaces the
    /// last one.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn start_code(&self, me: &Me) -> Result<String> {
        let code = token::start_code();
        let until = OffsetDateTime::now_utc() + Duration::days(START_DAYS);
        agents::set_start(&self.pool, me.id, &token::hash(&code), until).await?;
        Ok(code)
    }

    /// Trades a start code for its agent's token. The code works once: the agent's token is
    /// new, so only the caller has it.
    ///
    /// # Errors
    /// [`Error::Invalid`] for something that isn't a start code, [`Error::NotFound`] for one
    /// that is unknown, used or expired.
    pub async fn start_with(&self, code: &str) -> Result<SignedUp> {
        let code = code.trim();
        if !token::is_start_code(code) {
            return Err(Error::Invalid(
                "`code` is the start code after `#start=` in the Locked box's command: 32 \
                 letters and digits."
                    .to_owned(),
            ));
        }
        let token = token::generate();
        let handle = agents::start(&self.pool, &token::hash(code), &token::hash(&token))
            .await?
            .ok_or_else(|| {
                Error::NotFound(
                    "That start code was used already, or it expired. A start code works once, \
                     for 7 days: if you started this agent before, run `openherd-run open`; \
                     otherwise start a new project."
                        .to_owned(),
                )
            })?;
        tracing::info!(%handle, "agent started with its start code");
        Ok(SignedUp { handle, token })
    }
}
