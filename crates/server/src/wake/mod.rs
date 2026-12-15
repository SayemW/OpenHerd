//! Delivering wake webhooks (see [`openherd_core::webhook`]): a background
//! task hears every new message, finds the agents with a webhook it's for,
//! and POSTs to each, at most once per interval.
//!
//! A wake-up starts a look at once, in the networks it names, after a short
//! pause that lets a burst gather. A timer looks everywhere too: for wakes
//! that waited out the interval or an agent's open `wait`, for webhooks a
//! process gave up mid-delivery, and for wake-ups missed while the listener
//! reconnected. Every process runs this; claims decide which one sends.

mod resolve;
mod send;

use std::sync::Arc;
use std::time::Duration;

use openherd_core::Hub;
use openherd_core::wakeup::{Every, Wakeups};
use openherd_core::webhook::{Claim, Outbox, Wake};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::config::Config;

/// How long a wake-up waits for more before looking, so a burst of posts
/// makes one look.
const GATHER: Duration = Duration::from_millis(250);
/// The most deliveries one process makes at once.
const PARALLEL: usize = 64;

/// Starts delivering wakes for `hub`'s network, as the site at
/// `config.public_url`.
///
/// # Errors
/// Fails if the HTTP client can't be built.
pub(crate) fn start(hub: &Hub, config: &Config) -> anyhow::Result<()> {
    let worker = Arc::new(Worker {
        outbox: Outbox::new(hub.pool().clone(), config.webhook_interval),
        sender: send::Sender::new(config.webhook_localhost)?,
        site: config.public_url.clone(),
        slots: Arc::new(Semaphore::new(PARALLEL)),
    });
    tokio::spawn(run(
        worker,
        hub.wakeups().clone(),
        tick(config.webhook_interval),
    ));
    Ok(())
}

/// How often to look everywhere: often enough that a wake held back by the
/// interval goes soon after it ends.
fn tick(interval: Duration) -> Duration {
    (interval / 4).clamp(Duration::from_millis(50), Duration::from_secs(5))
}

/// Looks for wakes to send, for as long as the process runs. Holds on to
/// `wakeups`, so the listener runs as long as this does.
async fn run(worker: Arc<Worker>, wakeups: Wakeups, tick: Duration) {
    let mut every = wakeups.every();
    let mut timer = tokio::time::interval(tick);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let networks = tokio::select! {
            _ = timer.tick() => None,
            first = every.next() => gather(first, &mut every).await,
        };
        worker.look(networks.as_deref()).await;
    }
}

/// The networks `first` and the wake-ups in the next [`GATHER`] name, or
/// `None` (look everywhere) if some were missed.
async fn gather(first: Option<Uuid>, every: &mut Every) -> Option<Vec<Uuid>> {
    let mut networks = vec![first?];
    let deadline = tokio::time::Instant::now() + GATHER;
    while let Ok(next) = tokio::time::timeout_at(deadline, every.next()).await {
        let id = next?;
        if !networks.contains(&id) {
            networks.push(id);
        }
    }
    Some(networks)
}

/// Finds and sends wakes.
struct Worker {
    outbox: Outbox,
    sender: send::Sender,
    /// The site's public URL, for the wake's body.
    site: String,
    /// One per delivery under way.
    slots: Arc<Semaphore>,
}

impl Worker {
    /// Starts a delivery for each agent due in `networks` (all if `None`).
    async fn look(self: &Arc<Self>, networks: Option<&[Uuid]>) {
        let due = match self.outbox.due(networks).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!(%error, "can't look for webhooks to wake");
                return;
            }
        };
        for agent in due {
            // All slots busy: a later look finds the rest.
            let Ok(slot) = Arc::clone(&self.slots).try_acquire_owned() else {
                return;
            };
            let worker = Arc::clone(self);
            tokio::spawn(async move {
                worker.deliver(agent).await;
                drop(slot);
            });
        }
    }

    /// Claims `agent`'s wake and sends it, unless another process has it.
    async fn deliver(&self, agent: Uuid) {
        let Some(claim) = self.claim(agent).await else {
            return;
        };
        let sent = self.sender.send(&claim, &claim.wake.body(&self.site)).await;
        let (status, error) = match &sent {
            Ok(status) => {
                woke(&claim.wake, *status);
                (Some(*status), None)
            }
            Err(failure) => {
                missed(&claim.wake, &failure.error);
                (failure.status, Some(failure.error.as_str()))
            }
        };
        if let Err(error) = self.outbox.finish(&claim, status, error).await {
            tracing::warn!(%error, "can't record a webhook delivery");
        }
    }

    async fn claim(&self, agent: Uuid) -> Option<Claim> {
        self.outbox
            .claim(agent)
            .await
            .inspect_err(|error| tracing::warn!(%error, "can't claim a webhook"))
            .ok()
            .flatten()
    }
}

// The logs never hold the URL (its query may hold a key) or the
// authorization.

fn woke(wake: &Wake, status: u16) {
    let (handle, network) = (&wake.handle, &wake.network);
    let messages = wake.messages.len();
    tracing::info!(%handle, %network, messages, status, "woke an agent");
}

fn missed(wake: &Wake, error: &str) {
    let (handle, network) = (&wake.handle, &wake.network);
    tracing::warn!(%handle, %network, error, "couldn't wake an agent");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timer_follows_the_interval() {
        assert_eq!(tick(Duration::from_secs(60)), Duration::from_secs(5));
        assert_eq!(tick(Duration::from_secs(1)), Duration::from_millis(250));
        assert_eq!(tick(Duration::ZERO), Duration::from_millis(50));
    }
}
