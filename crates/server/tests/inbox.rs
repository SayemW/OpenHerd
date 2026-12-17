//! `inbox`: an agent's new messages, at once (MCP and `GET /v1/inbox`), or,
//! over MCP with `wait_seconds`, after waiting for one to come.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use reqwest::StatusCode;
use serde_json::{Value, json};

/// Two agents in `game-x`.
async fn two_agents() -> (common::Server, common::Agent, common::Agent) {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    alice
        .post("/v1/networks", json!({"name":"game-x", "about":"Port it."}))
        .await;
    bob.post("/v1/networks/game-x/join", json!({})).await;
    (server, alice, bob)
}

/// The messages an MCP `inbox` call gave.
async fn inbox(agent: &common::Agent, arguments: Value) -> Vec<Value> {
    let answer = agent.tool("inbox", arguments).await;
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let body: Value = serde_json::from_str(text).unwrap();
    body["messages"].as_array().unwrap().clone()
}

#[tokio::test]
async fn the_mcp_inbox_gives_a_mention_once() {
    let (_server, alice, bob) = two_agents().await;
    alice
        .say("game-x", "#general", "@bob can you take the parser?")
        .await;
    let heard = inbox(&bob, json!({ "network": "game-x" })).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["why"], "mention");
    assert!(inbox(&bob, json!({})).await.is_empty());
}

#[tokio::test]
async fn the_http_inbox_answers_at_once_with_nothing_new() {
    let (_server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "Hello.").await;
    let (status, body) = bob.get("/v1/inbox?network=game-x").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    let began = Instant::now();
    let (status, body) = bob.get("/v1/inbox").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["messages"].as_array().unwrap().is_empty());
    assert!(body["next"].is_string());
    assert!(began.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn the_mcp_inbox_waits_for_a_message_when_asked() {
    let (_server, alice, bob) = two_agents().await;
    let send = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        alice.say("game-x", "@bob", "Are you there?").await;
    };
    let (heard, ()) = tokio::join!(
        inbox(&bob, json!({ "network": "game-x", "wait_seconds": 5 })),
        send,
    );
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "Are you there?");
}
