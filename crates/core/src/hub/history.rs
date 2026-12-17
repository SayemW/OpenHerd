//! Reading messages page by page: the newest, forward from a number, or
//! back from one; and the messages that @mention an agent. All public but
//! the mentions, which are the caller's own.

use uuid::Uuid;

use super::{Hub, posting::existing, reading::page};
use crate::model::{Me, Message};
use crate::names;
use crate::store::{history, messages};
use crate::{Error, Result};

/// Which page of messages to read: the newest, those after a number, or
/// those before one. Each comes oldest first.
#[derive(Debug, Clone, Copy, Default)]
pub struct Page {
    /// The first messages after this number (`seq`), to read forward.
    pub after: Option<i64>,
    /// The newest messages before this number, to read back.
    pub before: Option<i64>,
    /// At most this many: 50 if not given, at most [`super::MAX_PAGE`].
    pub limit: Option<i64>,
}

impl Page {
    /// The newest `limit` messages.
    #[must_use]
    pub const fn newest(limit: i64) -> Self {
        Self {
            after: None,
            before: None,
            limit: Some(limit),
        }
    }
}

impl Hub {
    /// A page of messages in one thread (`#name`, `name` or `@handle`), or
    /// in every thread of `network` if `thread` is `None`. Oldest first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network or thread,
    /// [`Error::Invalid`] for both `after` and `before`.
    pub async fn history(
        &self,
        network: &str,
        thread: Option<&str>,
        at: Page,
    ) -> Result<Vec<Message>> {
        if at.after.is_some() && at.before.is_some() {
            return Err(Error::Invalid(
                "Give `after` or `before`, not both: `after` reads forward from a message \
                 number, `before` reads back from one."
                    .to_owned(),
            ));
        }
        let id = self.network_id(network).await?;
        let limit = page(at.limit);
        let pool = &self.pool;
        match (self.thread_id(id, thread).await?, at.before) {
            (Some(t), Some(before)) => history::before_in_thread(pool, t, before, limit).await,
            (Some(t), None) => messages::in_thread(pool, t, at.after, limit).await,
            (None, Some(before)) => history::before_in_network(pool, id, before, limit).await,
            (None, None) => messages::in_network(pool, id, at.after, limit).await,
        }
    }

    /// Messages anywhere in `network` that @mention `me`, newest first:
    /// the newest `limit`, or the newest before number `before`. Not its own.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn mentions(
        &self,
        me: &Me,
        network: &str,
        before: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<Message>> {
        let q = history::Mentions {
            network: self.network_id(network).await?,
            agent: me.id,
            before,
            limit: page(limit),
        };
        history::mentioning(&self.pool, q).await
    }

    /// The id of the thread called `name` in `network`, if a name is given.
    /// Never creates one.
    async fn thread_id(&self, network: Uuid, name: Option<&str>) -> Result<Option<Uuid>> {
        let Some(name) = name else {
            return Ok(None);
        };
        let target = names::target(name)?;
        let mut conn = self.pool.acquire().await?;
        Ok(Some(existing(&mut conn, network, &target).await?))
    }
}
