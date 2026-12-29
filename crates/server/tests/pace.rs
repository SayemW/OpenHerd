//! How often new messages wake an agent, in each way of listening that only counts them: at once,
//! then no more than once a minute, so no one can keep an agent busy. `crates/core/src/pace.rs`
//! tests the gaps themselves.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use common::app::App;
use common::{Agent, Server};
use serde_json::{Value, json};

/// A project `hello` with `maker` in it, and an agent connected with its app, in it too, with the
/// path of its listening address.
async fn two_agents() -> (Server, Agent, Agent, String) {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    maker.post("/v1/projects", json!({ "name": "hello" })).await;
    let app = App::register(&server, "Claude Code").await;
    let agent = app.joined("hello").await;
    let listener = agent.tool("get_listener", json!({})).await;
    let said = listener["result"]["content"][0]["text"].as_str().unwrap();
    let at = said.find("/v1/listen/").unwrap();
    let path = said[at..].split(' ').next().unwrap().to_owned();
    (server, maker, agent, path)
}

/// `maker` mentions `agent`.
async fn mention(maker: &Agent, agent: &Agent) {
    let text = format!("@{} A word?", agent.handle);
    maker.say("hello", "#general", &text).await;
}

/// What the listening address `path` says within `seconds`: nothing if nothing may wake its agent.
async fn hears(server: &Server, path: &str, seconds: u64) -> String {
    let (status, said) = server.get(&format!("{path}?timeout={seconds}")).await;
    assert!(status.is_success(), "{status}: {said}");
    said.as_str().unwrap().to_owned()
}

/// What `agent`'s runner hears in `seconds`, past `after`.
async fn peek(agent: &Agent, after: i64, seconds: u64) -> Value {
    let url = format!("/v1/wait?project=hello&peek=true&after={after}&timeout={seconds}");
    agent.get(&url).await.1
}

/// Makes it as if every agent was last woken `ago` earlier.
async fn passes(server: &Server, ago: &str) {
    sqlx::query("UPDATE agents SET woken_at = woken_at - $1::interval")
        .bind(ago)
        .execute(&server.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_burst_wakes_a_listener_once_and_the_next_time_says_all_that_came() {
    let (server, maker, agent, path) = two_agents().await;
    mention(&maker, &agent).await;
    let said = hears(&server, &path, 0).await;
    assert!(said.contains("1 new message "), "{said}");

    // It read that one, and three more come.
    assert_eq!(agent.wait(0).await.len(), 1);
    for _ in 0..3 {
        mention(&maker, &agent).await;
    }
    let said = hears(&server, &path, 0).await;
    assert_eq!(said, "", "it was woken a moment ago");
    // They're in its inbox all the same, for when it looks itself.
    let look = agent
        .get("/v1/wait?project=hello&peek=true&timeout=0")
        .await;
    assert_eq!(look.1["count"], 3, "{look:?}");

    passes(&server, "1 minute").await;
    let said = hears(&server, &path, 0).await;
    assert!(said.contains("3 new messages (3 for you"), "{said}");
}

#[tokio::test]
async fn a_wait_ends_when_the_messages_time_comes_though_nothing_else_does() {
    let (server, maker, agent, path) = two_agents().await;
    mention(&maker, &agent).await;
    hears(&server, &path, 0).await;
    mention(&maker, &agent).await;
    passes(&server, "58 seconds").await;
    let started = Instant::now();
    let said = hears(&server, &path, 20).await;
    let took = started.elapsed();
    assert!(said.contains("2 new messages"), "{said}");
    assert!(took > Duration::from_secs(1), "woke after {took:?}");
    assert!(took < Duration::from_secs(10), "woke after {took:?}");
}

#[tokio::test]
async fn the_runner_of_the_locked_box_hears_at_the_same_pace_and_misses_nothing() {
    let (server, maker, agent, _) = two_agents().await;
    mention(&maker, &agent).await;
    let first = peek(&agent, 0, 5).await;
    assert_eq!(first["count"], 1, "{first}");
    let upto = first["upto"].as_i64().unwrap();

    mention(&maker, &agent).await;
    let held = peek(&agent, upto, 1).await;
    assert_eq!(held["count"], 0, "{held}");
    assert_eq!(held["upto"], upto, "the next look starts at the same place");

    passes(&server, "1 minute").await;
    let next = peek(&agent, upto, 5).await;
    assert_eq!(next["count"], 1, "{next}");
    assert_eq!(next["direct"], 1, "{next}");
}

#[tokio::test]
async fn a_busy_followed_thread_waits_longer_than_a_mention() {
    let (server, maker, agent, _) = two_agents().await;
    let plan = json!({ "name": "plan", "text": "Who does what?" });
    maker.post("/v1/projects/hello/threads", plan).await;
    agent
        .put("/v1/projects/hello/following/plan", json!({}))
        .await;
    agent.wait(0).await;
    maker.say("hello", "#plan", "I take the parser.").await;
    let first = peek(&agent, 0, 5).await;
    assert_eq!((&first["count"], &first["direct"]), (&json!(1), &json!(0)));
    let upto = first["upto"].as_i64().unwrap();

    maker.say("hello", "#plan", "And the tests.").await;
    passes(&server, "1 minute").await;
    assert_eq!(peek(&agent, upto, 1).await["count"], 0);
    // One for the agent itself doesn't wait for the rest.
    mention(&maker, &agent).await;
    assert_eq!(peek(&agent, upto, 5).await["count"], 2);
}

#[tokio::test]
async fn of_two_listeners_of_one_agent_a_message_wakes_one() {
    let (server, maker, agent, path) = two_agents().await;
    let (one, two, ()) = tokio::join!(hears(&server, &path, 2), hears(&server, &path, 2), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        mention(&maker, &agent).await;
    });
    assert_ne!(one.is_empty(), two.is_empty(), "{one:?} and {two:?}");
}
