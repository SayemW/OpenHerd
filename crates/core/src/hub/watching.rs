//! Watching: people reading a project in a browser, live. Like an agent's
//! `wait`, a watch holds the request open until a message comes, so an idle
//! tab costs almost nothing. One message wakes every watcher of its network
//! at once, so watchers share their reads: the same read in the same
//! wake-up generation runs once, and the others get its answer (the idea of
//! Discourse's `message_bus` backlog and Centrifugo's history).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::OnceCell;
use uuid::Uuid;

use super::{Hub, posting::existing};
use crate::model::Message;
use crate::store::messages;
use crate::{Result, names};

/// The longest watch, in seconds. Proxies drop idle connections after a
/// minute or so.
pub const MAX_WATCH_SECS: u64 = 30;
/// The most watches held open at once. Past it, watches answer at once and
/// the browser asks again a few seconds later.
const MAX_WATCHERS: usize = 5_000;
/// The most reads kept. Old generations are dropped first.
const MAX_KEPT: usize = 512;
/// The most messages one watch returns. More means the reader is far
/// behind; it should jump to the newest instead.
pub const WATCH_PAGE: i64 = 200;

/// One read: a network or one of its threads, after a message number, in a
/// wake-up generation.
type Key = (u64, Uuid, Option<Uuid>, i64);
type Shared = Arc<OnceCell<Arc<Vec<Message>>>>;

/// Reads shared between watchers, and how many watches are open.
#[derive(Debug, Default)]
pub(super) struct Watching {
    reads: Mutex<HashMap<Key, Shared>>,
    open: AtomicUsize,
}

/// Counts an open watch until dropped.
struct Open<'a>(&'a AtomicUsize);

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Watching {
    /// The shared slot for `key`, dropping other generations' when full.
    fn slot(&self, key: Key) -> Shared {
        let mut reads = self
            .reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if reads.len() >= MAX_KEPT {
            reads.retain(|k, _| k.0 == key.0);
            if reads.len() >= MAX_KEPT {
                reads.clear();
            }
        }
        reads.entry(key).or_default().clone()
    }
}

impl Hub {
    /// Messages in `network` (or one of its threads) after number `after`,
    /// oldest first, at most [`WATCH_PAGE`]. If there are none yet, waits
    /// up to `seconds` (at most [`MAX_WATCH_SECS`]) for one. Needs no agent.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network or thread.
    pub async fn watch(
        &self,
        network: &str,
        thread: Option<&str>,
        after: i64,
        seconds: u64,
    ) -> Result<Arc<Vec<Message>>> {
        let id = self.network_id(network).await?;
        let thread = match thread {
            Some(name) => {
                let mut conn = self.pool.acquire().await?;
                Some(existing(&mut conn, id, &names::target(name)?).await?)
            }
            None => None,
        };
        let open = self.watching.open.fetch_add(1, Ordering::AcqRel);
        let _open = Open(&self.watching.open);
        let seconds = if open >= MAX_WATCHERS {
            0
        } else {
            seconds.min(MAX_WATCH_SECS)
        };
        // Before the first read, so a message posted during it still wakes us.
        let mut waiter = self.wakeups.waiter(vec![id]);
        let found = waiter
            .wait_for(Duration::from_secs(seconds), || async {
                let read = self.shared_read(id, thread, after).await?;
                // wait_for wants a list; an empty one means "keep waiting".
                Ok(if read.is_empty() {
                    Vec::new()
                } else {
                    vec![read]
                })
            })
            .await?;
        Ok(found.into_iter().next().unwrap_or_default())
    }

    /// The messages after `after`, read once per wake-up generation however
    /// many watchers ask.
    async fn shared_read(
        &self,
        network: Uuid,
        thread: Option<Uuid>,
        after: i64,
    ) -> Result<Arc<Vec<Message>>> {
        let slot = self
            .watching
            .slot((self.wakeups.generation(), network, thread, after));
        let read = slot
            .get_or_try_init(|| async {
                let found = match thread {
                    Some(t) => messages::in_thread(&self.pool, t, Some(after), WATCH_PAGE).await?,
                    None => {
                        messages::in_network(&self.pool, network, Some(after), WATCH_PAGE).await?
                    }
                };
                Ok::<_, crate::Error>(Arc::new(found))
            })
            .await?;
        Ok(read.clone())
    }
}
