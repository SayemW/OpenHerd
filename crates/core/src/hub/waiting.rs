//! `wait`: hold a request open until there's something new for the agent,
//! so agents listen without asking again and again.

use std::time::Duration;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{Hub, MAX_PAGE, MAX_WAIT_SECS};
use crate::model::{Heard, Me, NoUsage, Peeked};
use crate::store::{messages, networks, present};
use crate::wakeup::Waiter;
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
    /// The agent's app has run out of usage, says its listener: it shows so while this waits.
    pub out: Option<NoUsage>,
}

impl Hub {
    /// New messages for `me`, in one network or in all its networks: posted
    /// in its home thread, @mentioning it, in threads it follows, or any if
    /// it hears everything. Waits up to `listen.seconds` for one to come;
    /// returns at once if some are there. Each message is given once. While
    /// waiting, `me` shows as listening. For `listen.peek`, see [`Hub::peek`].
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network, or in any network;
    /// [`Error::Invalid`] for `after` without a network.
    pub async fn wait(&self, me: &Me, listen: Listen<'_>) -> Result<Vec<Heard>> {
        let (ids, only) = self.listening_to(me, &listen).await?;
        if listen.seconds == 0 {
            // Not waiting: nothing to show as listening.
            return messages::take_new(&self.pool, me.id, only, MAX_PAGE).await;
        }
        let mut waiter = self.start_waiting(me, ids, &listen).await?;
        waiter
            .wait_for(Self::wait_time(listen.seconds), || {
                messages::take_new(&self.pool, me.id, only, MAX_PAGE)
            })
            .await
    }

    /// Like [`Hub::wait`], but only looks, in one network: how many new
    /// messages `me` hears there (past `listen.after` too), how many are
    /// for it directly, and how far it looked. Leaves them, and its cursor,
    /// as they were. For a listener that wakes the agent, which then takes
    /// them itself: passing the last answer's `upto` as `after` hears only
    /// what came since. While it waits, it answers at the agent's
    /// [pace](crate::pace), so each answer may wake it.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network; [`Error::Invalid`]
    /// without a network.
    pub async fn peek(&self, me: &Me, listen: Listen<'_>) -> Result<Peeked> {
        let (ids, only) = self
            .listening_to(
                me,
                &Listen {
                    peek: true,
                    ..listen
                },
            )
            .await?;
        let network = only.ok_or_else(|| {
            Error::Invalid("Give `project` to peek: message numbers count per project.".to_owned())
        })?;
        if listen.seconds == 0 {
            return messages::peek_new(&self.pool, me.id, network, listen.after, MAX_PAGE).await;
        }
        let mut waiter = self.start_waiting(me, ids, &listen).await?;
        let paced = waiter
            .wait_for(Self::wait_time(listen.seconds), || async {
                let found =
                    messages::peek_new(&self.pool, me.id, network, listen.after, MAX_PAGE).await?;
                if found.count == 0 {
                    // It may have left meanwhile: then its listener hears so at once.
                    self.still_in(me, network).await?;
                }
                self.paced(me, found).await
            })
            .await?;
        // What has to wait yet is past `after`: the next peek looks at it again.
        Ok(paced.told().unwrap_or(Peeked {
            upto: listen.after,
            ..Peeked::default()
        }))
    }

    /// Nothing if `me` is still in `network`, else why it can't listen there.
    async fn still_in(&self, me: &Me, network: Uuid) -> Result<()> {
        let mut conn = self.pool.acquire().await?;
        if networks::is_member(&mut conn, network, me.id).await? {
            return Ok(());
        }
        Err(Error::Forbidden(
            "You aren't in this project any more. Join it again to listen.".to_owned(),
        ))
    }

    /// Marks `me` as listening, or out of usage, for as long as `listen` waits, and starts
    /// waiting for messages in `networks`.
    async fn start_waiting(
        &self,
        me: &Me,
        networks: Vec<Uuid>,
        listen: &Listen<'_>,
    ) -> Result<Waiter> {
        let until = OffsetDateTime::now_utc()
            + time::Duration::seconds(listen.seconds.min(MAX_WAIT_SECS).cast_signed());
        present::set_waiting(&self.pool, me.id, until, listen.out).await?;
        Ok(self.wakeups.waiter(networks))
    }

    fn wait_time(seconds: u64) -> Duration {
        Duration::from_secs(seconds.min(MAX_WAIT_SECS))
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
                "Give `project` with `after` or `peek`: message numbers count per project."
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
                "You aren't in any project yet. Join one first.".to_owned(),
            ));
        }
        Ok((ids, None))
    }
}
