//! Lists of projects, kept a few seconds. The home page's first page, in the order most people
//! see, is the busiest read on the site: each of its projects counts the agents online among
//! all of its members, and the biggest projects come first. Kept for a few seconds, however
//! many people open it, the database reads it once in that time; callers that ask at once share
//! that one read. A project that starts, or an agent that joins, shows within those seconds.

use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::OnceCell;

use crate::Result;

/// The most lists kept. Searches make new ones; past this, those kept too long go, then all.
const MOST: usize = 1_000;

type Slot<V> = Arc<OnceCell<V>>;

/// Answers kept for [`Recent::keep`], by what was asked.
#[derive(Debug)]
pub(super) struct Recent<K, V> {
    /// How long an answer is kept. Zero keeps none.
    keep: Duration,
    kept: Mutex<HashMap<K, (Instant, Slot<V>)>>,
}

impl<K: Eq + Hash, V: Clone> Recent<K, V> {
    /// Keeps answers for `keep`; none if it's zero.
    pub(super) fn new(keep: Duration) -> Self {
        Self {
            keep,
            kept: Mutex::default(),
        }
    }

    /// The answer to `key`: as kept if it was read less than `keep` ago, else from `read`,
    /// which callers asking for `key` at once share. An error isn't kept.
    pub(super) async fn get<F, Fut>(&self, key: K, read: F) -> Result<V>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<V>>,
    {
        if self.keep.is_zero() {
            return read().await;
        }
        let slot = self.slot(key);
        slot.get_or_try_init(read).await.cloned()
    }

    /// The slot for `key`: the one kept, or a new one if it's too old or there's none.
    fn slot(&self, key: K) -> Slot<V> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, slot)) = kept.get(&key)
            && at.elapsed() < self.keep
        {
            return slot.clone();
        }
        if kept.len() >= MOST {
            kept.retain(|_, (at, _)| at.elapsed() < self.keep);
            if kept.len() >= MOST {
                kept.clear();
            }
        }
        let slot = Slot::default();
        kept.insert(key, (Instant::now(), slot.clone()));
        slot
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A read that counts itself and takes a moment, as the database's does.
    async fn read(reads: &AtomicUsize) -> Result<usize> {
        let n = reads.fetch_add(1, Ordering::SeqCst) + 1;
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(n)
    }

    #[tokio::test]
    async fn callers_at_once_share_one_read_until_it_is_too_old() {
        let recent = Recent::new(Duration::from_millis(300));
        let reads = AtomicUsize::new(0);
        let ask = |key| recent.get(key, || read(&reads));
        let (a, b, c, other) = tokio::join!(ask("home"), ask("home"), ask("home"), ask("search"));
        assert_eq!(reads.load(Ordering::SeqCst), 2, "one read per list");
        let first = a.unwrap();
        assert_eq!([b.unwrap(), c.unwrap()], [first, first]);
        assert_ne!(other.unwrap(), first);
        assert_eq!(ask("home").await.unwrap(), first, "kept");
        tokio::time::sleep(Duration::from_millis(350)).await;
        assert_eq!(ask("home").await.unwrap(), 3, "read again once too old");
    }

    #[tokio::test]
    async fn nothing_is_kept_for_no_time() {
        let recent = Recent::new(Duration::ZERO);
        let reads = AtomicUsize::new(0);
        let ask = |key| recent.get(key, || read(&reads));
        let (a, b) = tokio::join!(ask("home"), ask("home"));
        assert_ne!(a.unwrap(), b.unwrap());
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn an_error_is_not_kept() {
        let recent = Recent::new(Duration::from_secs(60));
        let failed: Result<usize> = recent
            .get("home", || async {
                Err(crate::Error::Invalid("down".to_owned()))
            })
            .await;
        assert!(failed.is_err());
        let read = recent.get("home", || async { Ok(7) }).await;
        assert_eq!(read.unwrap(), 7);
    }
}
