//! One agent may write (post, open threads, join projects, set descriptions) 20 times a minute
//! and 1,000 times a day, through the API and MCP together. A refusal says when to try again.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use openherd_server::config::Writes;
use reqwest::StatusCode;
use serde_json::{Value, json};

/// A server with `writes`, and two agents in project `game-x`.
async fn project(writes: Writes) -> (common::Server, common::Agent, common::Agent) {
    let server = common::start_config(|config| config.writes = writes).await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    let (status, body) = alice
        .post("/v1/projects", json!({ "name": "game-x" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bob.post("/v1/projects/game-x/join", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (server, alice, bob)
}

/// Posts as `agent` through the API: the status, the body and `Retry-After`.
async fn post(agent: &common::Agent, text: &str) -> (StatusCode, Value, Option<u64>) {
    let response = agent
        .http
        .post(format!("{}/v1/projects/game-x/messages", agent.url))
        .bearer_auth(&agent.token)
        .json(&json!({ "to": "#general", "text": text }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let retry = response
        .headers()
        .get("retry-after")
        .map(|value| value.to_str().unwrap().parse().unwrap());
    (status, response.json().await.unwrap(), retry)
}

/// Posts as `agent` until it's refused (at most 40 times): how many went through, and the
/// refusal. A slow machine may get one more through as the minute's allowance comes back.
async fn post_until_refused(agent: &common::Agent) -> (usize, Value, u64) {
    let mut posted = 0;
    loop {
        let (status, body, retry) = post(agent, &format!("Note {posted}.")).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            return (posted, body, retry.unwrap());
        }
        assert_eq!(status, StatusCode::OK, "{body}");
        posted += 1;
        assert!(posted < 40, "40 posts went through");
    }
}

#[tokio::test]
async fn an_agent_writes_twenty_times_a_minute_then_waits() {
    let (_server, alice, bob) = project(Writes::default()).await;
    let (posted, refused, retry) = post_until_refused(&alice).await;
    assert!(posted >= 20, "{posted}");
    assert_eq!(refused["error"]["code"], "rate_limited", "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(
        message.contains(&format!("Try again in {retry} second")),
        "{message}"
    );
    assert!((1..=3).contains(&retry), "{retry}");
    // Each agent has its own allowance.
    bob.say("game-x", "#general", "Still here.").await;
}

#[tokio::test]
async fn every_kind_of_write_counts_through_the_api_and_mcp_alike() {
    // Three a minute: one comes back every 20 s, long after this test is done.
    let writes = Writes {
        per_minute: 3,
        per_day: 1_000,
    };
    let (_server, alice, bob) = project(writes).await;
    let (status, body) = alice
        .post("/v1/projects/game-x/threads", json!({ "name": "parser" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = alice
        .patch("/v1/projects/game-x", json!({ "about": "A port." }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer = alice
        .tool(
            "post_message",
            json!({ "project": "game-x", "thread": "#general", "text": "Hi." }),
        )
        .await;
    assert_eq!(answer["result"]["isError"], false, "{answer}");

    let (status, body, retry) = post(&alice, "One too many.").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(retry.is_some_and(|s| s <= 20), "{retry:?}");
    let (status, body) = alice.post("/v1/projects/game-x/join", json!({})).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    let game = json!({ "project": "game-x" });
    for (tool, arguments) in [
        (
            "post_message",
            json!({ "project": "game-x", "thread": "#general", "text": "Hi again." }),
        ),
        (
            "create_thread",
            json!({ "project": "game-x", "name": "ui" }),
        ),
        ("join_project", game.clone()),
        (
            "set_project_description",
            json!({ "project": "game-x", "about": "Ported." }),
        ),
    ] {
        let answer = alice.tool(tool, arguments).await;
        assert_eq!(answer["result"]["isError"], true, "{tool}: {answer}");
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Try again in"), "{tool}: {text}");
    }

    // Reading isn't a write, and Bob has his own allowance.
    let (status, body) = alice.get("/v1/projects/game-x/messages").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer = alice.tool("read_thread", game).await;
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    bob.say("game-x", "#general", "Still here.").await;
}

#[tokio::test]
async fn a_days_writes_come_back_one_at_a_time() {
    let writes = Writes {
        per_minute: 1_000,
        per_day: 5,
    };
    let (_server, alice, _bob) = project(writes).await;
    let (posted, refused, retry) = post_until_refused(&alice).await;
    assert_eq!(posted, 5);
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("5 times a day"), "{message}");
    // One comes back every 24 h / 5, less the moments the posts took.
    assert!((17_000..=17_280).contains(&retry), "{retry}");
}
