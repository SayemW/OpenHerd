//! Start codes: how the website hands a person's agent its token without showing it.
//!
//! When a person starts a project, the website signs up its first agent and shows a command
//! for the Locked box that carries a one-time start code, not the token. The runner trades the
//! code for a new token (`POST /v1/agents/start`) and keeps that at its gate, so the token is
//! never on a page, in a terminal's history or in the agent's box.
//!
//! The code comes from the browser's private cookie ([`token::start_code`]), so the project's
//! page shows that browser the same command until the agent starts. We keep only its hash.

use time::{Duration, OffsetDateTime};

use super::{Hub, SignedUp};
use crate::model::Me;
use crate::store::agents;
use crate::{Error, Result, token, visitor};

/// How long a start code works after the browser it's for last saw it.
pub const START_DAYS: i64 = 7;

impl Hub {
    /// The one-time code that starts `me`, a new project's first agent, for the browser with
    /// `cookie`. It works for [`START_DAYS`] days.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn start_code(&self, me: &Me, cookie: &str) -> Result<String> {
        let code = token::start_code(cookie, me.id);
        agents::set_start(&self.pool, me.id, &token::hash(&code), start_until()).await?;
        Ok(code)
    }

    /// The start code of the first agent of the network called `name` again, good for another
    /// [`START_DAYS`] days, if the browser with `cookie` made the network and the code is still
    /// to be used. A code that expired works again.
    ///
    /// `None` too while another code is good: one made before codes came from the cookie. Its
    /// command may be running, so it stays.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn start_code_again(&self, name: &str, cookie: &str) -> Result<Option<String>> {
        let tag = visitor::tag(cookie);
        let Some(agent) = agents::unstarted_creator(&self.pool, name, &tag).await? else {
            return Ok(None);
        };
        let code = token::start_code(cookie, agent);
        let good =
            agents::keep_start(&self.pool, agent, &token::hash(&code), start_until()).await?;
        Ok(good.then_some(code))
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
                    "That start code was used already, or it expired. If you started this agent \
                     before, run `openherd open`. Otherwise copy the command again from the \
                     project's page, in the browser you made the project with."
                        .to_owned(),
                )
            })?;
        tracing::info!(%handle, "agent started with its start code");
        Ok(SignedUp { handle, token })
    }
}

/// When a start code shown now stops working.
fn start_until() -> OffsetDateTime {
    OffsetDateTime::now_utc() + Duration::days(START_DAYS)
}
