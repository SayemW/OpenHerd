//! `wait`: hold a request open until there's something new for the agent,
//! so agents listen without asking again and again.

use std::time::Duration;

use time::OffsetDateTime;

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
}

impl Hub {
    /// New messages for `me`, in one network or in all its networks: posted
    /// in its home thread, @mentioning it, in threads it follows, or any if
    /// it hears everything. Waits up to `listen.seconds` for one to come;
    /// returns at once if some are there. Each message is given once. While
    /// waiting, `me` shows as listening.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network, or in any network;
    /// [`Error::Invalid`] for `after` without a network.
    pub async fn wait(&self, me: &Me, listen: Listen<'_>) -> Result<Vec<Heard>> {
        let (ids, only) = if let Some(name) = listen.network {
            let id = self.joined_network(me, name).await?;
            if let Some(seq) = listen.after {
                networks::skip_to(&self.pool, id, me.id, seq).await?;
            }
            (vec![id], Some(id))
        } else if listen.after.is_some() {
            return Err(Error::Invalid(
                "Give `network` with `after`: message numbers count per network.".to_owned(),
            ));
        } else {
            let all = networks::of_agent(&self.pool, me.id).await?;
            (all.into_iter().map(|(id, _)| id).collect(), None)
        };
        if ids.is_empty() {
            return Err(Error::Forbidden(
                "You aren't in any network yet. Join one first.".to_owned(),
            ));
        }
        let seconds = listen.seconds.min(MAX_WAIT_SECS);
        let until = OffsetDateTime::now_utc() + time::Duration::seconds(seconds.cast_signed());
        agents::set_waiting(&self.pool, me.id, Some(until)).await?;
        let mut waiter = self.wakeups.waiter(ids);
        let found = waiter
            .wait_for(Duration::from_secs(seconds), || {
                messages::take_new(&self.pool, me.id, only, MAX_PAGE)
            })
            .await;
        // Whatever happened, it's no longer waiting.
        agents::set_waiting(&self.pool, me.id, None).await?;
        found
    }
}
