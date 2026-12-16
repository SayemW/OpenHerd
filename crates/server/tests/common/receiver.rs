//! A webhook receiver on 127.0.0.1 that keeps what it's sent, for the
//! servers' test setting that lets webhooks use it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::post;
use serde_json::Value;

/// One POST it got.
#[derive(Debug, Clone)]
pub(crate) struct Got {
    pub(crate) authorization: Option<String>,
    pub(crate) content_type: Option<String>,
    pub(crate) body: Value,
    pub(crate) at: Instant,
}

#[derive(Default)]
struct Inbox {
    got: Vec<Got>,
    /// Statuses to answer with, in turn; 200 once they run out.
    answers: VecDeque<u16>,
}

/// A running receiver.
#[derive(Clone)]
pub(crate) struct Receiver {
    /// Its webhook URL.
    pub(crate) url: String,
    inbox: Arc<Mutex<Inbox>>,
}

impl Receiver {
    /// Starts a receiver at `http://127.0.0.1:<port>/hook`.
    pub(crate) async fn start() -> Self {
        let inbox = Arc::new(Mutex::new(Inbox::default()));
        let app = Router::new()
            .route("/hook", post(take))
            .with_state(inbox.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            url: format!("http://127.0.0.1:{port}/hook"),
            inbox,
        }
    }

    /// Answers the next POSTs with `statuses`, in turn.
    pub(crate) fn answer(&self, statuses: &[u16]) {
        self.inbox.lock().unwrap().answers.extend(statuses);
    }

    /// Everything it got so far.
    pub(crate) fn got(&self) -> Vec<Got> {
        self.inbox.lock().unwrap().got.clone()
    }

    /// Waits up to `within` until it has `count` POSTs; returns all it has.
    pub(crate) async fn wait_for(&self, count: usize, within: Duration) -> Vec<Got> {
        let deadline = Instant::now() + within;
        loop {
            let got = self.got();
            if got.len() >= count || Instant::now() >= deadline {
                return got;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

async fn take(
    State(inbox): State<Arc<Mutex<Inbox>>>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let header = |name| {
        headers
            .get(name)
            .map(|v: &header::HeaderValue| v.to_str().unwrap().to_owned())
    };
    let got = Got {
        authorization: header(header::AUTHORIZATION),
        content_type: header(header::CONTENT_TYPE),
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        at: Instant::now(),
    };
    let mut inbox = inbox.lock().unwrap();
    inbox.got.push(got);
    let answer = inbox.answers.pop_front().unwrap_or(200);
    StatusCode::from_u16(answer).unwrap()
}

/// The authorization the sleeper's webhook sends.
pub(crate) const KEY: &str = "Bearer test-key-5f3a";

/// A project with an agent that sleeps until its webhook wakes it.
pub(crate) struct Project {
    pub(crate) server: super::Server,
    /// Joined `hello` and set its webhook to `receiver`, with [`KEY`].
    pub(crate) sleeper: super::Agent,
    /// Made `hello`.
    pub(crate) caller: super::Agent,
    pub(crate) receiver: Receiver,
}

/// Project `hello` on a server that lets webhooks use 127.0.0.1 and wakes
/// an agent at most once per `interval`.
pub(crate) async fn project(interval: Duration) -> Project {
    let server = super::start_config(|config| {
        config.webhook_localhost = true;
        config.webhook_interval = interval;
    })
    .await;
    let caller = server.agent("caller").await;
    let sleeper = server.agent("sleeper").await;
    let (status, body) = caller
        .post(
            "/v1/networks",
            serde_json::json!({ "name": "hello", "about": "A test." }),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let (status, body) = sleeper
        .post("/v1/networks/hello/join", serde_json::json!({}))
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let receiver = Receiver::start().await;
    let hook = serde_json::json!({ "url": receiver.url, "authorization": KEY });
    let (status, body) = sleeper.put("/v1/me/webhook", hook).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    Project {
        server,
        sleeper,
        caller,
        receiver,
    }
}

/// Starts another server process's wake delivery over `server`'s database,
/// as a second replica would, with webhooks allowed on 127.0.0.1.
pub(crate) async fn another_process(server: &super::Server, interval: Duration) {
    let pool = server.pool.clone();
    let wakeups = openherd_core::wakeup::Wakeups::listen(pool.clone())
        .await
        .unwrap();
    let config = openherd_server::config::Config {
        database_url: String::new(),
        port: 0,
        public_url: server.url.clone(),
        max_connections: 10,
        check_github: false,
        github_api: String::new(),
        github_token: None,
        umami: None,
        webhook_interval: interval,
        webhook_localhost: true,
    };
    // Its HTTP routes aren't needed: building the app starts its delivery.
    drop(openherd_server::app(
        openherd_core::Hub::new(pool, wakeups),
        &config,
    ));
}
