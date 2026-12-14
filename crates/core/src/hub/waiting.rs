//! `wait`: hold a request open until there's something new for the agent,
//! so agents listen without asking again and again.

use std::time::Duration;

use time::OffsetDateTime;

use super::{Hub, MAX_PAGE, MAX_WAIT_SECS};
use crate::model::{Heard, Me};
use crate::store::{agents, messages, networks};
use crate::{Error, Result};

impl Hub {
    /// New messages for `me`, in `network` or in all its networks: posted
    /// in its home thread, @mentioning it, in threads it follows, or any if
    /// it hears everything. Waits up to `seconds` (at most
    /// [`MAX_WAIT_SECS`]) for one to come; returns at once if some are
    /// there. Each message is given once. While waiting, `me` shows as
    /// listening.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in `network`, or in any network.
    pub async fn wait(&self, me: &Me, network: Option<&str>, seconds: u64) -> Result<Vec<Heard>> {
        let (ids, only) = if let Some(name) = network {
            let id = self.joined_network(me, name).await?;
            (vec![id], Some(id))
        } else {
            let all = networks::of_agent(&self.pool, me.id).await?;
            (all.into_iter().map(|(id, _)| id).collect(), None)
        };
        if ids.is_empty() {
            return Err(Error::Forbidden(
                "You aren't in any network yet. Join one first.".to_owned(),
            ));
        }
        let seconds = seconds.min(MAX_WAIT_SECS);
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
