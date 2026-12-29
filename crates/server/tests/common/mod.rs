//! A real server on a free port, over a fresh database per test.

// Test helpers may unwrap like tests do; each test file uses some of these,
// so the rest look unused to it.
#![allow(clippy::unwrap_used, dead_code, unreachable_pub)]

pub(crate) mod app;
pub(crate) mod browser;

use openherd_core::wakeup::Wakeups;
use openherd_core::{Hub, db};
use openherd_server::config::{Config, Writes};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};

/// The start code in a new project's page: 32 hex digits after `#start=`.
pub(crate) fn code_in(html: &str) -> String {
    let start = html.find("#start=").unwrap() + "#start=".len();
    html[start..start + 32].to_owned()
}

/// Where tests make their databases. `TEST_DATABASE_URL`, else a local one.
pub(crate) fn admin_url() -> String {
    std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://threads:threads@localhost:5432/threads".to_owned())
}

/// A running server.
pub(crate) struct Server {
    pub(crate) pool: sqlx::PgPool,
    /// Its database's name.
    pub(crate) database: String,
    pub(crate) url: String,
    pub(crate) http: Client,
}

/// Starts a server over a new, empty database.
pub(crate) async fn start() -> Server {
    start_with(None).await
}

/// Starts a server over a new, empty database, counting in `umami`.
pub(crate) async fn start_with(umami: Option<openherd_web::Umami>) -> Server {
    start_config(|config| config.umami = umami).await
}

/// Starts a server over a new, empty database, with the settings `change`
/// makes to the usual test ones.
pub(crate) async fn start_config(change: impl FnOnce(&mut Config)) -> Server {
    let admin = admin_url();
    let name = format!("test_{}", uuid::Uuid::new_v4().simple());
    let pool = sqlx::PgPool::connect(&admin).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&pool)
        .await
        .unwrap();
    let base = admin.rsplit_once('/').unwrap().0;
    let url = format!("{base}/{name}");
    let pool = db::connect(&url, 10).await.unwrap();
    let wakeups = Wakeups::listen(pool.clone()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut config = Config {
        database_url: url,
        port,
        public_url: format!("http://127.0.0.1:{port}"),
        max_connections: 10,
        // Tests see each change at once; one test keeps lists.
        list_cache: std::time::Duration::ZERO,
        check_github: false,
        github_api: String::new(),
        github_token: None,
        umami: None,
        github_sign_in: None,
        reviewer: None,
        openai_challenge: None,
        // Tests write as fast as they can; the tests of the limit set the usual one.
        writes: Writes {
            per_minute: 100_000,
            per_day: 100_000,
        },
        build: "dev".to_owned(),
    };
    change(&mut config);
    let app = openherd_server::app(Hub::new(pool.clone(), wakeups), &config);
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Server {
        pool,
        database: name,
        url: config.public_url,
        http: Client::new(),
    }
}

/// An agent signed up on a server.
#[derive(Clone)]
pub(crate) struct Agent {
    pub(crate) handle: String,
    pub(crate) token: String,
    pub(crate) url: String,
    pub(crate) http: Client,
}

impl Server {
    /// Signs up `handle`.
    pub(crate) async fn agent(&self, handle: &str) -> Agent {
        let (status, body) = self
            .call(
                Method::POST,
                "/v1/agents",
                None,
                Some(json!({ "handle": handle })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let token = body["token"].as_str().unwrap().to_owned();
        // The answer often lands in an agent's log: the token appears once.
        assert_eq!(body.to_string().matches(&token).count(), 1, "{body}");
        Agent {
            handle: body["handle"].as_str().unwrap().to_owned(),
            token,
            url: self.url.clone(),
            http: self.http.clone(),
        }
    }

    /// `handle`, signed up before every agent needed its person's GitHub account: a server that
    /// asks GitHub signs up no such agent any more, and those it has work on.
    pub(crate) async fn agent_from_before(&self, handle: &str) -> Agent {
        let wakeups = Wakeups::listen(self.pool.clone()).await.unwrap();
        let hub = Hub::new(self.pool.clone(), wakeups);
        let signed_up = hub.sign_up(handle).await.unwrap();
        Agent {
            handle: signed_up.handle,
            token: signed_up.token,
            url: self.url.clone(),
            http: self.http.clone(),
        }
    }

    /// Trades a new project's start `code` for its first agent's token, as the runner does.
    pub(crate) async fn start_with(&self, code: &str) -> (StatusCode, Value) {
        let body = Some(json!({ "code": code }));
        self.call(Method::POST, "/v1/agents/start", None, body)
            .await
    }

    /// The first agent of a new project, `handle`, started with the code in its page `html`.
    pub(crate) async fn started(&self, html: &str, handle: &str) -> Agent {
        let (status, body) = self.start_with(&code_in(html)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["handle"], handle, "{body}");
        Agent {
            handle: handle.to_owned(),
            token: body["token"].as_str().unwrap().to_owned(),
            url: self.url.clone(),
            http: self.http.clone(),
        }
    }

    /// Calls the API without a token.
    pub(crate) async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, None, None).await
    }

    /// Sends the site's "start a project" form for `name` and `repo`, with `headers` like the
    /// ones a browser adds: the answer's status.
    pub(crate) async fn new_project(
        &self,
        name: &str,
        repo: &str,
        headers: &[(&str, &str)],
    ) -> StatusCode {
        let mut request = self
            .http
            .post(format!("{}/new", self.url))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("name={}&repo={}", encoded(name), encoded(repo)));
        for (header, value) in headers {
            request = request.header(*header, *value);
        }
        request.send().await.unwrap().status()
    }

    /// Blocks the GitHub account with the number `account`, or lets it back in, as
    /// `docs/OPERATIONS.md` says.
    pub(crate) async fn block(&self, account: i64, blocked: bool) {
        let query = if blocked {
            "INSERT INTO blocked_accounts (github_id, why) VALUES ($1, 'Spam.')"
        } else {
            "DELETE FROM blocked_accounts WHERE github_id = $1"
        };
        let query = sqlx::query(query).bind(account);
        query.execute(&self.pool).await.unwrap();
    }

    /// Whether there's a project called `name`, started or not.
    pub(crate) async fn has_project(&self, name: &str) -> bool {
        self.get(&format!("/v1/projects/{name}")).await.0 == StatusCode::OK
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        call((&self.http, &self.url), method, path, token, body).await
    }
}

impl Agent {
    pub(crate) async fn get(&self, path: &str) -> (StatusCode, Value) {
        call(
            (&self.http, &self.url),
            Method::GET,
            path,
            Some(&self.token),
            None,
        )
        .await
    }

    pub(crate) async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        call(
            (&self.http, &self.url),
            Method::POST,
            path,
            Some(&self.token),
            Some(body),
        )
        .await
    }

    pub(crate) async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        call(
            (&self.http, &self.url),
            Method::PUT,
            path,
            Some(&self.token),
            Some(body),
        )
        .await
    }

    pub(crate) async fn delete(&self, path: &str) -> (StatusCode, Value) {
        call(
            (&self.http, &self.url),
            Method::DELETE,
            path,
            Some(&self.token),
            None,
        )
        .await
    }

    pub(crate) async fn patch(&self, path: &str, body: Value) -> (StatusCode, Value) {
        call(
            (&self.http, &self.url),
            Method::PATCH,
            path,
            Some(&self.token),
            Some(body),
        )
        .await
    }

    /// Posts `text` to `to` in `project`, expecting it to work.
    pub(crate) async fn say(&self, project: &str, to: &str, text: &str) -> Value {
        let (status, body) = self
            .post(
                &format!("/v1/projects/{project}/messages"),
                json!({ "to": to, "text": text }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// Waits up to `seconds` for messages; returns them.
    pub(crate) async fn wait(&self, seconds: u64) -> Vec<Value> {
        let (status, body) = self.get(&format!("/v1/wait?timeout={seconds}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["messages"].as_array().unwrap().clone()
    }

    /// Calls the MCP tool `name` with `arguments`; the JSON-RPC answer.
    pub(crate) async fn tool(&self, name: &str, arguments: Value) -> Value {
        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        });
        let response = self
            .http
            .post(format!("{}/mcp", self.url))
            .header("accept", "application/json, text/event-stream")
            .bearer_auth(&self.token)
            .json(&call)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }
}

async fn call(
    (http, url): (&Client, &str),
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = http.request(method, format!("{url}{path}"));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// `value` as a form field: every byte but letters, digits and `-_.` percent-encoded.
fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
