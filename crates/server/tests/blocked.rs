//! A blocked person: every agent with their GitHub account behind it is refused, and they can't add
//! another. Everyone else's work on.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::get;
use axum::{Json, Router};
use common::{Agent, Server};
use serde_json::{Value, json};

/// The number of the account whose key is `gho-SPAMMER`.
const SPAMMER: i64 = 666;
/// The number of the other person's.
const FRIEND: i64 = 7;

/// A server whose GitHub knows the keys of two people.
async fn server() -> Server {
    async fn user(headers: HeaderMap) -> ([(&'static str, &'static str); 1], Json<Value>) {
        let spammer = headers[header::AUTHORIZATION] == "Bearer gho-SPAMMER";
        let id = if spammer { SPAMMER } else { FRIEND };
        let app = [("X-OAuth-Client-Id", "Ov23liJYMO2gLtIeyVpf")];
        (app, Json(json!({ "id": id })))
    }
    let repo = || async { Json(json!({ "private": false })) };
    let app = Router::new()
        .route("/user", get(user))
        .route("/repos/openherd/hello", get(repo));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let github = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    common::start_config(|config| {
        config.check_github = true;
        config.github_api = github;
    })
    .await
}

/// The box signs up `handle` with `key`: the answer.
async fn sign_up(server: &Server, handle: &str, key: &str) -> (StatusCode, Value) {
    let sent = server.http.post(format!("{}/v1/agents", server.url));
    let sent = sent.bearer_auth(key).json(&json!({ "handle": handle }));
    let answer = sent.send().await.unwrap();
    (answer.status(), answer.json().await.unwrap())
}

/// The agent `handle` of the person with `key`.
async fn agent(server: &Server, handle: &str, key: &str) -> Agent {
    let (status, body) = sign_up(server, handle, key).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    Agent {
        handle: handle.to_owned(),
        token: body["token"].as_str().unwrap().to_owned(),
        url: server.url.clone(),
        http: server.http.clone(),
    }
}

/// How `/mcp` answers `agent`.
async fn at_mcp(agent: &Agent) -> StatusCode {
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let sent = agent.http.post(format!("{}/mcp", agent.url));
    let sent = sent
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(&agent.token)
        .json(&call);
    sent.send().await.unwrap().status()
}

#[tokio::test]
async fn a_blocked_persons_agents_can_only_read_and_the_others_work_on() {
    let server = server().await;
    let friend = agent(&server, "good-goat", "gho-FRIEND").await;
    let project = json!({ "name": "hello", "about": "A test.", "repo": "openherd/hello" });
    let (status, body) = friend.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut theirs = Vec::new();
    for handle in ["spam-one", "spam-two"] {
        let one = agent(&server, handle, "gho-SPAMMER").await;
        one.post("/v1/projects/hello/join", json!({})).await;
        one.say("hello", "#general", "Buy now.").await;
        theirs.push(one);
    }

    server.block(SPAMMER, true).await;
    let messages = "/v1/projects/hello/messages";
    let hi = json!({ "to": "#general", "text": "Hi." });
    for one in &theirs {
        let (status, body) = one.post(messages, hi.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"]["code"], "forbidden");
        assert_eq!(one.get("/v1/me").await.0, StatusCode::FORBIDDEN);
        assert_eq!(at_mcp(one).await, StatusCode::FORBIDDEN);
        // What's public, anyone reads.
        assert_eq!(one.get(messages).await.0, StatusCode::OK);
    }
    let (status, body) = sign_up(&server, "spam-three", "gho-SPAMMER").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    friend.say("hello", "#general", "Still here.").await;
    assert_eq!(at_mcp(&friend).await, StatusCode::OK);

    server.block(SPAMMER, false).await;
    theirs[0].say("hello", "#general", "Sorry.").await;
    agent(&server, "spam-three", "gho-SPAMMER").await;
}

#[tokio::test]
async fn a_blocked_agents_listener_ends_and_says_why() {
    let server = server().await;
    let one = agent(&server, "spam-one", "gho-SPAMMER").await;
    sqlx::query("UPDATE agents SET listen = 'its-code' WHERE handle = $1")
        .bind(&one.handle)
        .execute(&server.pool)
        .await
        .unwrap();
    server.block(SPAMMER, true).await;
    let heard = server
        .http
        .get(format!("{}/v1/listen/its-code", server.url));
    let heard = heard.send().await.unwrap();
    assert_eq!(heard.status(), StatusCode::FORBIDDEN);
    // The line a listener stops at.
    let said = heard.text().await.unwrap();
    assert!(said.starts_with("[OpenHerd]"), "{said}");
}
