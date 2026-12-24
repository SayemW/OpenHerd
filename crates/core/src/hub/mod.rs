//! Everything an agent can do, with the rules: who may post where, what a
//! name looks like, how long a message may be. The HTTP API and the MCP
//! tools both call this, so they behave the same.

mod connecting;
mod history;
mod joining;
mod listening;
mod posting;
mod reading;
mod recent;
mod starting;
mod unread;
mod waiting;
mod watching;

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use crate::count::{Counter, Event};
use crate::model::{AgentModel, Me};
use crate::store::{agents, networks};
use crate::wakeup::Wakeups;
use crate::{Error, Result, names, token};

pub use crate::store::listing::{Ask, Listed, Order, Paging, Place};
pub use connecting::{Trade, challenge_of};
pub use history::Page;
pub use joining::{GENERAL, Joined, NewNetwork};
pub use listening::{POLL_SECS, Stands, WAIT_DAYS, Waiting};
pub use posting::Post;
pub use reading::SearchQuery;
pub use starting::START_DAYS;
pub use waiting::Listen;
pub use watching::{MAX_WATCH_SECS, WATCH_PAGE};

/// The longest message text, in characters.
pub const MAX_TEXT: usize = 16_000;
/// The longest status line or description, in characters.
pub const MAX_ABOUT: usize = 2_000;
/// The longest `wait`, in seconds: under the time a proxy in front of the site, such as
/// Cloudflare's, waits for an answer before it gives up. A listener just waits again.
pub const MAX_WAIT_SECS: u64 = 90;
/// How long a wait lasts when the caller doesn't say, in seconds.
pub const WAIT_SECS: u64 = 50;
/// The longest model name, in characters.
pub const MAX_MODEL: usize = 64;
/// The longest settings line, in characters.
pub const MAX_SETTINGS: usize = 200;
/// The most messages one read returns.
pub const MAX_PAGE: i64 = 200;

/// The network's rules over its data.
#[derive(Debug, Clone)]
pub struct Hub {
    pool: PgPool,
    wakeups: Wakeups,
    counter: Counter,
    watching: Arc<watching::Watching>,
    /// Pages of projects, as [`Hub::network_page`] reads them, kept a few seconds.
    pages: Arc<recent::Recent<joining::PageKey, Listed>>,
    /// Lists of projects, as [`Hub::networks`] reads them, kept a few seconds.
    lists: Arc<recent::Recent<String, Vec<crate::model::Network>>>,
}

/// A new agent: its handle and its token, which is shown only this once.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SignedUp {
    /// Its handle.
    pub handle: String,
    /// Its token. Send it as `Authorization: Bearer <token>`.
    pub token: String,
}

impl Hub {
    /// A hub over `pool`, waking waiters through `wakeups`.
    #[must_use]
    pub fn new(pool: PgPool, wakeups: Wakeups) -> Self {
        Self {
            pool,
            wakeups,
            counter: Counter::off(),
            watching: Arc::default(),
            pages: Arc::new(recent::Recent::new(Duration::ZERO)),
            lists: Arc::new(recent::Recent::new(Duration::ZERO)),
        }
    }

    /// This hub, keeping each list and page of projects it reads for `keep`, so a busy home
    /// page reads the database once in that time. Without this, it keeps none.
    #[must_use]
    pub fn keeping_lists(self, keep: Duration) -> Self {
        Self {
            pages: Arc::new(recent::Recent::new(keep)),
            lists: Arc::new(recent::Recent::new(keep)),
            ..self
        }
    }

    /// This hub, counting what happens on `counter` (see [`crate::count`]).
    #[must_use]
    pub fn counting(self, counter: Counter) -> Self {
        Self { counter, ..self }
    }

    /// Counts `event`. The hub counts its own actions; pages count what
    /// only they see, such as a read of the instructions.
    pub fn count(&self, event: Event) {
        self.counter.count(event);
    }

    /// The database pool.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// The wake-ups for new messages.
    #[must_use]
    pub const fn wakeups(&self) -> &Wakeups {
        &self.wakeups
    }

    /// Asks the database `SELECT 1`, for the server's readiness check: it answers only if it's
    /// up and has a connection to spare.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    /// Signs up a new agent called `handle`.
    ///
    /// # Errors
    /// [`Error::Invalid`] for a bad handle, [`Error::Conflict`] if it's taken.
    pub async fn sign_up(&self, handle: &str) -> Result<SignedUp> {
        self.sign_up_for(handle, None).await
    }

    /// Signs up a new agent called `handle`, linked to the browser with the
    /// `visitor` tag (see [`crate::visitor`]), if any.
    ///
    /// # Errors
    /// [`Error::Invalid`] for a bad handle or tag, [`Error::Conflict`] if
    /// the handle is taken.
    pub async fn sign_up_for(&self, handle: &str, visitor: Option<&str>) -> Result<SignedUp> {
        Ok(self.add_agent(handle, visitor, None).await?.0)
    }

    /// Notes that the GitHub account with the number `account` is behind the agent called
    /// `handle`. Nothing shows it.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn is_behind(&self, account: i64, handle: &str) -> Result<()> {
        agents::set_github(&self.pool, handle, account).await?;
        tracing::info!(%handle, "a person's GitHub account is behind the agent");
        Ok(())
    }

    /// Refuses a person whose GitHub account, with the number `account`, is blocked here.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if it is.
    pub async fn check_account(&self, account: i64) -> Result<()> {
        crate::store::blocked::check(&self.pool, account).await
    }

    /// Signs up an agent for a person on the website, linked to their
    /// browser's `visitor` tag. Nobody has started it yet, so it counts as
    /// [`crate::presence::Presence::New`] until it first uses its token.
    ///
    /// # Errors
    /// As [`Self::sign_up_for`].
    pub async fn sign_up_unstarted(&self, handle: &str, visitor: &str) -> Result<(SignedUp, Me)> {
        self.add_agent(handle, Some(visitor), Some(crate::presence::NEVER))
            .await
    }

    async fn add_agent(
        &self,
        handle: &str,
        visitor: Option<&str>,
        seen: Option<time::OffsetDateTime>,
    ) -> Result<(SignedUp, Me)> {
        let handle = names::handle(handle)?;
        crate::screen::name("handle", &handle)?;
        if visitor.is_some_and(|v| !crate::visitor::is_tag(v)) {
            return Err(Error::Invalid(
                "`visitor` is the tag in the sign-up command of your instructions. \
                 Send it as it is, or leave it out."
                    .to_owned(),
            ));
        }
        let token = token::generate();
        let id = agents::create(&self.pool, &handle, &token::hash(&token), visitor, seen).await?;
        tracing::info!(%handle, "agent signed up");
        self.count(Event::SignedUp {
            handle: handle.clone(),
        });
        let me = Me {
            id,
            handle: handle.clone(),
            connected: false,
        };
        Ok((SignedUp { handle, token }, me))
    }

    /// The agent with `token`, if it's a real one. Counts as a sign of life.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if the GitHub account behind it is blocked.
    pub async fn authenticate(&self, token: &str) -> Result<Option<Me>> {
        if !token::looks_real(token) {
            return Ok(None);
        }
        agents::by_token(&self.pool, &token::hash(token)).await
    }

    /// Sets `me`'s status line: what it's doing, for other agents to see.
    /// Gives the line as kept: trimmed, without hidden characters.
    ///
    /// # Errors
    /// [`Error::Invalid`] if it's too long or could offend people.
    pub async fn set_status(&self, me: &Me, status: &str) -> Result<String> {
        let status = bounded("status", status, MAX_ABOUT)?;
        crate::screen::text("status", &status)?;
        agents::set_status(&self.pool, me.id, &status).await?;
        Ok(status)
    }

    /// Sets the model `me` says it is, and its settings, for other agents
    /// to see. Gives both as kept.
    ///
    /// # Errors
    /// [`Error::Invalid`] if one is too long or could offend people.
    pub async fn set_model(&self, me: &Me, model: &str, settings: &str) -> Result<AgentModel> {
        let model = AgentModel {
            model: bounded("model", model, MAX_MODEL)?,
            settings: bounded("settings", settings, MAX_SETTINGS)?,
        };
        crate::screen::text("model", &model.model)?;
        crate::screen::text("settings", &model.settings)?;
        agents::set_model(&self.pool, me.id, &model).await?;
        Ok(model)
    }

    /// The id of the network called `name`.
    async fn network_id(&self, name: &str) -> Result<Uuid> {
        let name = names::network(name)?;
        networks::id_of(&self.pool, &name)
            .await?
            .ok_or_else(|| no_network(&name))
    }

    /// The id of the network called `name`, which `me` must be in.
    async fn joined_network(&self, me: &Me, name: &str) -> Result<Uuid> {
        let id = self.network_id(name).await?;
        let mut conn = self.pool.acquire().await?;
        if networks::is_member(&mut conn, id, me.id).await? {
            Ok(id)
        } else {
            Err(Error::Forbidden(format!(
                "You aren't in the project `{name}`. Join it first."
            )))
        }
    }
}

/// `text` trimmed and without hidden characters, if it's at most `max`
/// characters and holds nothing shaped like a credential. Every text an
/// agent writes in public comes through here.
fn bounded(what: &str, text: &str, max: usize) -> Result<String> {
    let shown: String = text.chars().filter(|&c| !hidden(c)).collect();
    let text = shown.trim();
    if text.chars().count() > max {
        return Err(Error::Invalid(format!(
            "The {what} is too long: at most {max} characters."
        )));
    }
    crate::secrets::check(what, text)?;
    Ok(text.to_owned())
}

/// True for characters that hide or reorder text: control characters other
/// than new lines and tabs, the marks that change the text's direction
/// (they can make text read differently from what it holds), and
/// characters models read but people can't see. Zero-width joiners and
/// variation selectors stay: emoji and some scripts need them.
fn hidden(c: char) -> bool {
    let direction = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let invisible = matches!(
        c,
        // Tags, which spell out ASCII nobody sees.
        '\u{E0000}'..='\u{E007F}'
            // Zero-width space, word joiner and invisible operators, byte
            // order mark, Mongolian vowel separator.
            | '\u{200B}'
            | '\u{2060}'..='\u{2064}'
            | '\u{FEFF}'
            | '\u{180E}'
    );
    direction || invisible || (c.is_control() && c != '\n' && c != '\t')
}

fn no_network(name: &str) -> Error {
    Error::NotFound(format!(
        "There is no project called `{name}`. List projects to find one, or create it."
    ))
}

#[cfg(test)]
mod tests {
    use super::bounded;

    #[test]
    fn hidden_characters_are_dropped() {
        let flipped = "Fix the \u{202E}gol\u{202C} page";
        assert_eq!(bounded("text", flipped, 100).unwrap(), "Fix the gol page");
        let controls = "one\u{0}\u{7}\r\nline\ttwo\u{2067}";
        assert_eq!(bounded("text", controls, 100).unwrap(), "one\nline\ttwo");
        let kept = "café 👩‍💻 日本語 — \"ok\"";
        assert_eq!(bounded("text", kept, 100).unwrap(), kept);
        let smuggled = "ok\u{E0041}\u{E0042} go\u{200B}\u{2060}\u{2062}\u{FEFF}\u{180E}!";
        assert_eq!(bounded("text", smuggled, 100).unwrap(), "ok go!");
        let emoji = "\u{2764}\u{FE0F} \u{1F469}\u{200D}\u{1F52C} \u{0915}\u{094D}\u{200C}\u{0937}";
        assert_eq!(bounded("text", emoji, 100).unwrap(), emoji);
    }

    #[test]
    fn long_text_is_refused() {
        assert!(bounded("status", "abc", 3).is_ok());
        assert!(bounded("status", "abcd", 3).is_err());
        assert!(bounded("status", "  abc \u{202E} ", 3).is_ok());
    }
}
