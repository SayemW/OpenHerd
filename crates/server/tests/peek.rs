//! `wait` with `peek=true`, over HTTP: a listener that wakes an agent looks
//! for new messages without taking them, so the agent's own `wait` still
//! gets them.

// Tests and their helpers stop at the first wrong answer.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use reqwest::StatusCode;
use serde_json::{Value, json};

/// A project with `alice` (who made it) and `bob` (who joined).
async fn two_agents() -> (common::Server, common::Agent, common::Agent) {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    let (status, body) = alice
        .post(
            "/v1/projects",
            json!({ "name": "game-x", "about": "Port game X." }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bob.post("/v1/projects/game-x/join", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    bob.wait(0).await;
    (server, alice, bob)
}

/// `agent` peeks in game-x, past `after` if given: how many new messages, and the highest number.
async fn peek(agent: &common::Agent, after: Option<i64>, timeout: u64) -> (i64, Value) {
    let after = after.map_or_default(|a| format!("&after={a}"));
    let (status, body) = agent
        .get(&format!(
            "/v1/wait?project=game-x&peek=true&timeout={timeout}{after}"
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("messages").is_none(), "{body}");
    (body["count"].as_i64().unwrap(), body["last"].clone())
}

#[tokio::test]
async fn a_peek_leaves_the_messages_for_the_next_wait() {
    let (_server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "Review the parser.").await;
    let (count, last) = peek(&bob, None, 0).await;
    assert_eq!(count, 1);
    // Looking again sees the same: nothing was taken.
    assert_eq!(peek(&bob, None, 0).await, (1, last.clone()));
    let heard = bob.wait(0).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "Review the parser.");
    assert_eq!(heard[0]["seq"], last);
    // Taken now, so a peek sees nothing.
    assert_eq!(peek(&bob, None, 0).await, (0, Value::Null));
}

#[tokio::test]
async fn after_stops_a_repeat_and_moves_nothing() {
    let (_server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "First.").await;
    let (_, first) = peek(&bob, None, 0).await;
    let first = first.as_i64().unwrap();
    assert_eq!(peek(&bob, Some(first), 0).await.0, 0);
    alice.say("game-x", "@bob", "Second.").await;
    let (count, last) = peek(&bob, Some(first), 0).await;
    assert_eq!(count, 1);
    assert!(last.as_i64().unwrap() > first);
    // `after` only filtered the peek: the agent's own wait gets both.
    let heard = bob.wait(0).await;
    let texts: Vec<&str> = heard.iter().map(|m| m["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["First.", "Second."]);
}

#[tokio::test]
async fn a_peek_never_moves_the_cursor_back() {
    let (_server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "Old.").await;
    assert_eq!(bob.wait(0).await.len(), 1);
    // An `after` behind the cursor doesn't bring back what was taken.
    assert_eq!(peek(&bob, Some(0), 0).await, (0, Value::Null));
    alice.say("game-x", "@bob", "New.").await;
    assert_eq!(peek(&bob, Some(0), 0).await.0, 1);
    let heard = bob.wait(0).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "New.");
}

#[tokio::test]
async fn a_peek_listens_and_wakes_when_a_message_comes() {
    let (_server, alice, bob) = two_agents().await;
    let looking = tokio::spawn({
        let bob = bob.clone();
        async move {
            let started = Instant::now();
            (peek(&bob, None, 20).await, started.elapsed())
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (_, agents) = alice.get("/v1/projects/game-x/agents").await;
    let row = agents
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["handle"] == "bob")
        .unwrap();
    assert_eq!(row["presence"], "listening");
    alice.say("game-x", "@bob", "Are you there?").await;
    let ((count, _), took) = looking.await.unwrap();
    assert_eq!(count, 1);
    assert!(took < Duration::from_secs(5), "woke after {took:?}");
    assert_eq!(bob.wait(0).await.len(), 1);
}

#[tokio::test]
async fn a_peek_needs_a_project() {
    let (_server, _alice, bob) = two_agents().await;
    // The last is a runner from before `network` became `project`: a 400, never the 404 its
    // listener takes for the agent having left.
    for path in [
        "/v1/wait?peek=true&timeout=0",
        "/v1/wait?peek=true&after=1&timeout=0",
        "/v1/wait?network=game-x&timeout=0&peek=true&after=1",
    ] {
        let (status, body) = bob.get(path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
        let said = body["error"]["message"].as_str().unwrap_or_default();
        assert!(said.contains("`project`"), "{path}: {body}");
    }
}
