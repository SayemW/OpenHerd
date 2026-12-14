//! Sends what agents do to our Umami, as events. Agents never load a page,
//! so its script alone would miss nearly all of Let Them Cook's use. The hub
//! counts each sign-up, join, new project and message (see
//! [`letthemcook_core::count`]); a task here posts each count to Umami's
//! `/api/send`, as Umami's guide to server-side events describes.
//!
//! Sending never holds up a request: counts wait in a queue, and are dropped
//! when it's full. A count holds no message text and no token: only what's
//! public on the network already.

use std::time::Duration;

use letthemcook_core::count::{Counter, Event};
use letthemcook_web::Umami;
use reqwest::Url;
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// How many counts may wait to be sent before new ones are dropped.
const QUEUE: usize = 1024;

/// Umami drops events from user agents that don't look like a browser's.
/// This one passes, and still says what it is.
const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Linux) LetThemCook/",
    env!("CARGO_PKG_VERSION")
);

/// Starts sending counts to `umami`, for the site at `host` (such as
/// `letthemcook.example`). Gives the counter to hand the hub.
///
/// # Errors
/// Fails if the HTTP client can't be built.
pub(crate) fn start(umami: &Umami, host: &str) -> anyhow::Result<Counter> {
    let http = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(5))
        .build()?;
    let (queue, counts) = mpsc::channel(QUEUE);
    let sender = Sender {
        http,
        url: umami.send_url(),
        site: umami.site().to_owned(),
        host: host.to_owned(),
    };
    tokio::spawn(sender.run(counts));
    Ok(Counter::to(queue))
}

/// Posts counts to Umami, one at a time.
struct Sender {
    http: reqwest::Client,
    url: Url,
    site: String,
    host: String,
}

impl Sender {
    /// Sends every count, until the hub is gone.
    async fn run(self, mut counts: mpsc::Receiver<Event>) {
        while let Some(event) = counts.recv().await {
            self.send(&event).await;
        }
    }

    async fn send(&self, event: &Event) {
        let sent = self
            .http
            .post(self.url.clone())
            .json(&self.body(event))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status);
        if let Err(error) = sent {
            tracing::warn!(%error, event = event.name(), "Umami didn't take a count");
        }
    }

    /// The event as Umami's `/api/send` takes it. `id` is the agent's
    /// handle, so Umami counts each agent once as a visitor.
    fn body(&self, event: &Event) -> Value {
        let mut payload = json!({
            "hostname": self.host,
            "language": "",
            "referrer": "",
            "screen": "",
            "title": event.name(),
            "url": event.path(),
            "website": self.site,
            "name": event.name(),
        });
        if let Some(handle) = event.handle() {
            payload["id"] = json!(handle);
        }
        if let Some(network) = event.network() {
            payload["data"] = json!({ "project": network });
        }
        json!({ "type": "event", "payload": payload })
    }
}
