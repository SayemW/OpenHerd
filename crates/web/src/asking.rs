//! How the site keeps what GitHub says about repositories (READMEs, pictures): it asks once for
//! a repository at a time, and a full cache lets its oldest answers go.
//!
//! After a deploy the caches are empty, and a busy home page asks about the same repositories
//! many times a second. Asking GitHub each time would spend the hour's allowance (5,000 calls
//! with our token) in seconds, and then the check that a new project's repository is public,
//! which shares it, would refuse every new project until the hour is up. Letting only the oldest
//! answers go keeps GitHub's tags for the rest, and asking with a tag that's still good doesn't
//! count against the allowance.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use tokio::sync::OnceCell;

/// Repositories being asked about. Callers asking about one that is wait for that answer
/// instead of asking GitHub again.
#[derive(Debug)]
pub(crate) struct Asking<V> {
    asking: Arc<Mutex<HashMap<String, Arc<OnceCell<V>>>>>,
}

impl<V> Clone for Asking<V> {
    fn clone(&self) -> Self {
        Self {
            asking: self.asking.clone(),
        }
    }
}

impl<V> Default for Asking<V> {
    fn default() -> Self {
        Self {
            asking: Arc::default(),
        }
    }
}

impl<V: Clone> Asking<V> {
    /// What `ask` answers about `repo`, asked once however many callers want it at the same
    /// time. If the caller asking goes away, one of the others asks instead.
    pub(crate) async fn once<F, Fut>(&self, repo: &str, ask: F) -> V
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = V>,
    {
        let slot = self.lock().entry(repo.to_owned()).or_default().clone();
        let answer = slot.get_or_init(ask).await.clone();
        let mut asking = self.lock();
        if asking.get(repo).is_some_and(|s| Arc::ptr_eq(s, &slot)) {
            asking.remove(repo);
        }
        answer
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<OnceCell<V>>>> {
        self.asking.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The most a cache holds: entries, and bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Room {
    /// The most entries.
    pub(crate) most: usize,
    /// The most bytes.
    pub(crate) budget: usize,
}

/// Makes room in `kept` for a new entry of `size` bytes, letting the oldest go (by when each
/// was asked for, as `of` gives it with its size) while there's no room.
pub(crate) fn make_room<V>(
    kept: &mut HashMap<String, V>,
    room: Room,
    size: usize,
    of: impl Fn(&V) -> (Instant, usize),
) {
    let mut used: usize = kept.values().map(|v| of(v).1).sum();
    while kept.len() >= room.most || used + size > room.budget {
        let Some(oldest) = kept
            .iter()
            .min_by_key(|(_, v)| of(v).0)
            .map(|(repo, _)| repo.clone())
        else {
            return;
        };
        used -= kept.remove(&oldest).map_or(0, |v| of(&v).1);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn callers_at_once_ask_once() {
        let asking = Asking::default();
        let asked = AtomicUsize::new(0);
        let counted = &asked;
        let ask = |repo: &'static str| {
            asking.once(repo, move || async move {
                counted.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(50)).await;
                format!("about {repo}")
            })
        };
        let (a, b, c) = tokio::join!(ask("o/hello"), ask("o/hello"), ask("o/other"));
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert_eq!(a, b);
        assert_eq!(c, "about o/other");
        // Done asking: the next caller asks again (its cache has the answer by then).
        ask("o/hello").await;
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_full_cache_lets_its_oldest_go() {
        let now = Instant::now();
        let ago = |secs| now.checked_sub(Duration::from_secs(secs)).unwrap_or(now);
        let mut kept: HashMap<String, (Instant, usize)> = HashMap::new();
        for (repo, age, size) in [("a", 30, 10), ("b", 10, 10), ("c", 20, 10)] {
            kept.insert(repo.to_owned(), (ago(age), size));
        }
        let room = Room {
            most: 3,
            budget: 40,
        };
        // Three entries is full: the oldest goes.
        make_room(&mut kept, room, 5, |v| *v);
        assert_eq!(names(&kept), ["b", "c"]);
        // 20 bytes kept and 25 coming is over 40: the oldest goes, and only it.
        make_room(&mut kept, room, 25, |v| *v);
        assert_eq!(names(&kept), ["b"]);
        // Bigger than the whole budget: all go.
        make_room(&mut kept, room, 50, |v| *v);
        assert!(kept.is_empty());
    }

    fn names<V>(kept: &HashMap<String, V>) -> Vec<&str> {
        let mut names: Vec<&str> = kept.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
}
