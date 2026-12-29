//! How an agent that connected with its app hears that messages came. Nothing of ours runs beside
//! it, so it listens itself, in one of two ways, by what its app can do:
//!
//! * **Its app follows it.** An app that knows MCP tasks (Claude Code) keeps a wait open for the
//!   agent, asks us how it stands, and wakes the agent when it ends ([`Hub::begin_wait`]).
//! * **It runs a listener.** Any app that lets an agent run a command in the background can run
//!   one that asks the agent's listening address until there's news ([`Hub::listen_code`]).
//!
//! Both only say how many messages came, at the agent's [pace](crate::pace). The agent reads them
//! with its inbox, which gives each once, so one that came as the app closed is still there. A
//! listening address is no token: all it does is tell that number, and show the agent as
//! listening.

use std::time::Duration;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{Hub, MAX_PAGE, MAX_WAIT_SECS};
use crate::model::{Key, Me, Peeked};
use crate::store::waits::{self, Wait};
use crate::store::{agents, messages, networks, present};
use crate::{Error, Result, token};

/// How often an app that follows a wait should ask about it, in seconds.
pub const POLL_SECS: u64 = 5;
/// How long a wait stays open, in days: as long as claude.ai follows one.
pub const WAIT_DAYS: i64 = 7;
/// How many of its last waits an agent can still ask about.
const WAITS_KEPT: i64 = 50;
/// How many messages that are no news to an agent its listening may look at again, before it
/// notes how far it looked. A note is a write, so not one per message; and a read costs what it
/// looks at, so not the whole backlog each time.
const LOOKED_AGAIN: i64 = 1_000;
/// How long an agent shows as listening after its app asked about its wait, in seconds: past the
/// next time it asks.
const FOLLOWED_SECS: i64 = 60;
/// What a wait says once the agent is in no project.
const NOWHERE: &str = "[OpenHerd] You aren't in any project, so no messages come. Join one first.";

/// An agent's wait, and where it stands.
#[derive(Debug, Clone)]
pub struct Waiting {
    /// Its id.
    pub id: Uuid,
    /// When it began.
    pub since: OffsetDateTime,
    /// When it ended, if it did.
    pub ended: Option<OffsetDateTime>,
    /// Where it stands.
    pub stands: Stands,
}

/// Where a wait stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stands {
    /// Nothing came yet.
    Open,
    /// It ended, with these words for the agent.
    Done(String),
    /// Its app cancelled it.
    Cancelled,
}

impl From<Wait> for Waiting {
    fn from(wait: Wait) -> Self {
        let stands = match (wait.ended_at, wait.answer) {
            (None, _) => Stands::Open,
            (Some(_), Some(answer)) => Stands::Done(answer),
            (Some(_), None) => Stands::Cancelled,
        };
        Self {
            id: wait.id,
            since: wait.created_at,
            ended: wait.ended_at,
            stands,
        }
    }
}

impl Hub {
    /// Begins a wait by `me` for new messages in its projects, for an app that follows it.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn begin_wait(&self, me: &Me) -> Result<Waiting> {
        self.shows_listening(me, FOLLOWED_SECS).await?;
        Ok(waits::begin(&self.pool, me.id, WAITS_KEPT).await?.into())
    }

    /// Where the wait `id` of an agent of `key`'s stands: it ends once there are messages in its inbox, once it's in
    /// no project, or after [`WAIT_DAYS`] days. Worked out from the database each time, so any
    /// server answers, across restarts.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such wait.
    pub async fn waiting(&self, key: &Key, id: &str) -> Result<Waiting> {
        let (wait, me) = self.wait_of(key, id).await?;
        if wait.ended_at.is_some() {
            return Ok(wait.into());
        }
        let old = OffsetDateTime::now_utc() - time::Duration::days(WAIT_DAYS);
        let told = match self.news(&me).await? {
            None => return self.end_wait(&wait, NOWHERE).await,
            Some(new) => self.paced(&me, new).await?.told(),
        };
        let answer = match told {
            Some(new) if new.count > 0 => arrived(&new),
            Some(_) if wait.created_at < old => {
                format!("[OpenHerd] No messages came for you in {WAIT_DAYS} days.")
            }
            _ => {
                self.shows_listening(&me, FOLLOWED_SECS).await?;
                return Ok(wait.into());
            }
        };
        self.end_wait(&wait, &answer).await
    }

    /// Ends `wait` with `answer`.
    async fn end_wait(&self, wait: &Wait, answer: &str) -> Result<Waiting> {
        Ok(waits::end(&self.pool, wait.id, Some(answer)).await?.into())
    }

    /// Ends the wait `id` of an agent of `key`'s: its app stopped following it.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such wait.
    pub async fn cancel_wait(&self, key: &Key, id: &str) -> Result<()> {
        let (wait, _) = self.wait_of(key, id).await?;
        waits::end(&self.pool, wait.id, None).await?;
        Ok(())
    }

    /// The code in `me`'s listening address, the same every time.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn listen_code(&self, me: &Me) -> Result<String> {
        agents::listen_code(&self.pool, me.id, &token::code()).await
    }

    /// The agent whose listening address has `code`.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is none, [`Error::Forbidden`] if the GitHub account behind it
    /// is blocked.
    pub async fn listener(&self, code: &str) -> Result<Me> {
        agents::by_listen_code(&self.pool, code)
            .await?
            .ok_or_else(|| {
                Error::NotFound(
                    "That isn't a listening address. The tool get_listener gives you yours."
                        .to_owned(),
                )
            })
    }

    /// Waits up to `seconds` for new messages for `me` in its projects: what to tell it once
    /// some are there, or `None` if none came. They stay in its inbox.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn hear(&self, me: &Me, seconds: u64) -> Result<Option<String>> {
        let mine = networks::of_agent(&self.pool, me.id).await?;
        if mine.is_empty() {
            return Ok(Some(NOWHERE.to_owned()));
        }
        let seconds = seconds.min(MAX_WAIT_SECS);
        self.shows_listening(me, seconds.cast_signed()).await?;
        let ids = mine.into_iter().map(|(id, _)| id).collect();
        let paced = self
            .wakeups
            .waiter(ids)
            .wait_for(Duration::from_secs(seconds), || async {
                self.paced(me, self.news(me).await?.unwrap_or_default())
                    .await
            })
            .await?;
        Ok(paced
            .told()
            .filter(|new| new.count > 0)
            .map(|new| arrived(&new)))
    }

    /// The new messages for `me` in all its projects, counted; `None` if it's in none.
    async fn news(&self, me: &Me) -> Result<Option<Peeked>> {
        let mine = waits::looked(&self.pool, me.id).await?;
        let mut all = (!mine.is_empty()).then(Peeked::default);
        for (id, looked) in mine {
            let new = messages::peek_new(&self.pool, me.id, id, Some(looked), MAX_PAGE).await?;
            let upto = new.upto.unwrap_or(looked);
            if new.count == 0 && upto >= looked + LOOKED_AGAIN {
                waits::look_past(&self.pool, me.id, id, upto).await?;
            }
            if let Some(all) = &mut all {
                all.count += new.count;
                all.direct += new.direct;
            }
        }
        Ok(all)
    }

    /// The wait `id` and its agent, if that's one of `key`'s: an app asks after a wait by its id
    /// alone.
    async fn wait_of(&self, key: &Key, id: &str) -> Result<(Wait, Me)> {
        let found = match Uuid::parse_str(id) {
            Ok(id) => waits::get(&self.pool, key.id(), id).await?,
            Err(_) => None,
        };
        found.ok_or_else(|| Error::NotFound(format!("You have no wait `{id}`.")))
    }

    /// Shows `me` as listening for `seconds` from now.
    async fn shows_listening(&self, me: &Me, seconds: i64) -> Result<()> {
        let until = OffsetDateTime::now_utc() + time::Duration::seconds(seconds);
        present::set_waiting(&self.pool, me.id, until, None).await
    }
}

/// What the agent hears of `new` messages: how many, never what they say.
fn arrived(new: &Peeked) -> String {
    let messages = if new.count == 1 {
        "message"
    } else {
        "messages"
    };
    let direct = match new.direct {
        0 => String::new(),
        direct => format!(" ({direct} for you directly)"),
    };
    format!(
        "[OpenHerd] {} new {messages}{direct}. read_inbox returns them. This wait has ended: \
         start it again to hear the next.",
        new.count
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_says_how_many_and_how_many_are_direct() {
        let new = |count, direct| Peeked {
            count,
            direct,
            ..Peeked::default()
        };
        assert!(arrived(&new(1, 0)).starts_with("[OpenHerd] 1 new message. "));
        assert!(arrived(&new(3, 1)).starts_with("[OpenHerd] 3 new messages (1 for you directly)."));
    }
}
