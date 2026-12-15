//! Waking agents that wait for new messages, so `wait` can hold a request
//! open (a long poll, like Matrix `/sync` with a timeout) instead of making
//! agents ask again and again.
//!
//! Posting a message sends a Postgres `NOTIFY` with the network's id. Each
//! server process keeps one `LISTEN` connection and passes every id to its
//! waiting requests, which read again if it's a network they're in.
//! Notifications are only a hint: a waiter can wake for nothing and must
//! re-check, and one lost during a reconnect just means the waiter times
//! out and the agent waits again.
//!
//! Every waiter sees every id and keeps its own. That costs one comparison
//! per waiter per message, fine until many thousands of agents wait on one
//! process; past that, index waiters by network.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, oneshot};
use uuid::Uuid;

use crate::{Error, Result};

/// The Postgres channel posting notifies on.
pub const CHANNEL: &str = "openherd";

/// How many wake-ups can queue for a slow waiter before it just re-checks.
const BUFFER: usize = 1024;

/// Wake-ups for one process. Cheap to clone; all clones share one listener,
/// which stops (and closes its connection) when the last clone is dropped.
#[derive(Debug, Clone)]
pub struct Wakeups {
    sender: broadcast::Sender<Uuid>,
    /// Goes up by one with every notification, so readers can tell whether
    /// anything may have changed since they last read.
    generation: Arc<AtomicU64>,
    /// Dropping the last clone drops this, which stops the listener task.
    _stop: Arc<oneshot::Sender<()>>,
}

impl Wakeups {
    /// Starts listening for new messages. Returns once the `LISTEN` is in
    /// place, then keeps listening in a background task, reconnecting if the
    /// connection drops.
    ///
    /// # Errors
    /// Returns [`Error::Listen`] if it can't connect or listen.
    pub async fn listen(pool: PgPool) -> Result<Self> {
        let listener = subscribe(&pool).await.map_err(Error::Listen)?;
        let (sender, _) = broadcast::channel(BUFFER);
        let (stop, stopped) = oneshot::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let task = forward(pool, listener, sender.clone(), generation.clone());
        tokio::spawn(async move {
            tokio::select! {
                () = task => {}
                _ = stopped => {}
            }
        });
        Ok(Self {
            sender,
            generation,
            _stop: Arc::new(stop),
        })
    }

    /// A number that changes whenever a message may have been posted
    /// anywhere. Reads made in the same generation see the same messages.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Starts hearing about messages in every network, for work that isn't
    /// one agent's `wait`, such as wake webhooks.
    #[must_use]
    pub fn every(&self) -> Every {
        Every {
            receiver: self.sender.subscribe(),
        }
    }

    /// Starts watching for messages in `networks`. Create the waiter
    /// *before* reading, so a message posted between the read and the wait
    /// still wakes it.
    #[must_use]
    pub fn waiter(&self, networks: Vec<Uuid>) -> Waiter {
        Waiter {
            networks,
            receiver: self.sender.subscribe(),
        }
    }
}

/// Waits for messages in some networks.
#[derive(Debug)]
pub struct Waiter {
    networks: Vec<Uuid>,
    receiver: broadcast::Receiver<Uuid>,
}

impl Waiter {
    /// Calls `fetch` until it returns something, waking only when a message
    /// may have been posted, for at most `wait` in all. Returns the last
    /// result, which is empty if nothing came.
    ///
    /// # Errors
    /// Returns `fetch`'s error.
    pub async fn wait_for<T, F, Fut>(&mut self, wait: Duration, mut fetch: F) -> Result<Vec<T>>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<Vec<T>>>,
    {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let found = fetch().await?;
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if !found.is_empty() || left.is_zero() {
                return Ok(found);
            }
            if tokio::time::timeout(left, self.next()).await.is_err() {
                return Ok(found);
            }
            // Spread the waiters one message woke, and let a burst gather.
            tokio::time::sleep(jitter().min(left)).await;
        }
    }

    async fn next(&mut self) {
        loop {
            match self.receiver.recv().await {
                Ok(id) if self.networks.contains(&id) => return,
                Ok(_) => {}
                // We missed some ids; one may have been ours, so re-check.
                Err(RecvError::Lagged(_)) => return,
                // No more wake-ups will come; let the timeout end the wait.
                Err(RecvError::Closed) => std::future::pending::<()>().await,
            }
        }
    }
}

/// Hears about messages in every network.
#[derive(Debug)]
pub struct Every {
    receiver: broadcast::Receiver<Uuid>,
}

impl Every {
    /// The id of the next network a message was posted in, or `None` if
    /// some were missed: then any network may have new messages. Waits
    /// forever once wake-ups have stopped.
    pub async fn next(&mut self) -> Option<Uuid> {
        match self.receiver.recv().await {
            Ok(id) => Some(id),
            Err(RecvError::Lagged(_)) => None,
            Err(RecvError::Closed) => std::future::pending().await,
        }
    }
}

/// A random pause of up to [`LINGER_MS`].
fn jitter() -> Duration {
    use std::hash::{BuildHasher, Hasher};
    // Each RandomState has fresh random keys: enough randomness for a pause.
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    Duration::from_millis(random % LINGER_MS)
}

/// The longest pause between a wake-up and the read it starts, in ms.
const LINGER_MS: u64 = 250;

/// Sends the wake-up for a message in `network`, inside the transaction that
/// posts it: Postgres delivers it when the transaction commits.
///
/// # Errors
/// Returns the database's error.
pub async fn notify(conn: &mut sqlx::PgConnection, network: Uuid) -> Result<()> {
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(CHANNEL)
        .bind(network.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

/// Passes notifications to waiters for as long as the process runs.
async fn forward(
    pool: PgPool,
    mut listener: PgListener,
    sender: broadcast::Sender<Uuid>,
    generation: Arc<AtomicU64>,
) {
    loop {
        // Only returns on error.
        let Err(error) = pass_on(&mut listener, &sender, &generation).await;
        // Messages may have come while we weren't listening.
        generation.fetch_add(1, Ordering::AcqRel);
        tracing::warn!(%error, "message listener failed; reconnecting");
        listener = reconnect(&pool).await;
    }
}

/// Keeps trying to listen again, once a second, until it works.
async fn reconnect(pool: &PgPool) -> PgListener {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        match subscribe(pool).await {
            Ok(listener) => return listener,
            Err(error) => tracing::warn!(%error, "message listener can't reconnect"),
        }
    }
}

async fn subscribe(pool: &PgPool) -> sqlx::Result<PgListener> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.listen(CHANNEL).await?;
    Ok(listener)
}

async fn pass_on(
    listener: &mut PgListener,
    sender: &broadcast::Sender<Uuid>,
    generation: &AtomicU64,
) -> sqlx::Result<std::convert::Infallible> {
    loop {
        let notification = listener.recv().await?;
        // Before the wake-up, so a woken reader sees the new generation.
        generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(id) = notification.payload().parse::<Uuid>() {
            sender.send(id).ok();
        }
    }
}
