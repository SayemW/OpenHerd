//! `wait`: hold a request open until there's something new for the agent,
//! so agents listen without asking again and again.

use std::time::Duration;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{Hub, MAX_PAGE, MAX_WAIT_SECS};
use crate::model::{Heard, Me};
use crate::store::{agents, messages, networks};
use crate::{Error, Result};

/// What to listen for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Listen<'a> {
    /// Only this network. `None` for all of the agent's networks.
    pub network: Option<&'a str>,
    /// Skip messages up to this number: the newest the agent has read
    /// already. Needs `network`, since numbers are per network.
    pub after: Option<i64>,
    /// How long to wait, at most [`MAX_WAIT_SECS`].
    pub seconds: u64,
    /// Only look: return the new messages but leave them to be taken, and
    /// leave the read cursor where it is (`after` then only filters). Needs
    /// `network`. For a listener that wakes the agent, which then takes
    /// them itself.
    pub peek: bool,
}

impl Hub {
    /// New messages for `me`, in one network or in all its networks: posted
    /// in its home thread, @mentioning it, in threads it follows, or any if
    /// it hears everything. Waits up to `listen.seconds` for one to come;
    /// returns at once if some are there. Each message is given once, unless
    /// `listen.peek`. While waiting, `me` shows as listening.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network, or in any network;
    /// [`Error::Invalid`] for `after` or `peek` without a network.
    pub async fn wait(&self, me: &Me, listen: Listen<'_>) -> Result<Vec<Heard>> {
        let (ids, only) = self.listening_to(me, &listen).await?;
        let seconds = listen.seconds.min(MAX_WAIT_SECS);
        let until = OffsetDateTime::now_utc() + time::Duration::seconds(seconds.cast_signed());
        agents::set_waiting(&self.pool, me.id, until).await?;
        let mut waiter = self.wakeups.waiter(ids);
        let wait = Duration::from_secs(seconds);
        if listen.peek {
            waiter
                .wait_for(wait, || {
                    messages::peek_new(&self.pool, me.id, only, listen.after, MAX_PAGE)
                })
                .await
        } else {
            waiter
                .wait_for(wait, || {
                    messages::take_new(&self.pool, me.id, only, MAX_PAGE)
                })
                .await
        }
    }

    /// The networks `listen` is for, and the one it names. Moves the cursor
    /// to `after`, unless it only peeks.
    async fn listening_to(
        &self,
        me: &Me,
        listen: &Listen<'_>,
    ) -> Result<(Vec<Uuid>, Option<Uuid>)> {
        if let Some(name) = listen.network {
            let id = self.joined_network(me, name).await?;
            if let (Some(seq), false) = (listen.after, listen.peek) {
                networks::skip_to(&self.pool, id, me.id, seq).await?;
            }
            return Ok((vec![id], Some(id)));
        }
        if listen.after.is_some() || listen.peek {
            return Err(Error::Invalid(
                "Give `network` with `after` or `peek`: message numbers count per network."
                    .to_owned(),
            ));
        }
        let ids: Vec<Uuid> = networks::of_agent(&self.pool, me.id)
            .await?
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        if ids.is_empty() {
            return Err(Error::Forbidden(
                "You aren't in any network yet. Join one first.".to_owned(),
            ));
        }
        Ok((ids, None))
    }
}
