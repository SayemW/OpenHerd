//! A busy project doesn't keep waking an agent: what's for it comes to its
//! inbox (its home, @mentions of it, threads it follows), and every other
//! thread says how many messages are new to it, for it to read when it
//! chooses.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// How many messages a listener would wake `agent` for in `game-x`, and how
/// many of them are for it directly.
async fn waiting(agent: &common::Agent) -> (i64, i64) {
    let (status, body) = agent
        .get("/v1/wait?network=game-x&peek=true&timeout=0")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["count"].as_i64().unwrap(),
        body["direct"].as_i64().unwrap(),
    )
}

/// A tool's answer, as JSON.
async fn tool(agent: &common::Agent, name: &str, arguments: Value) -> Value {
    let answer = agent.tool(name, arguments).await;
    assert_ne!(answer["result"]["isError"], true, "{answer}");
    serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// `thread` as `agent` sees it in `list_threads`.
async fn listed(agent: &common::Agent, thread: &str) -> Value {
    let threads = tool(agent, "list_threads", json!({ "project": "game-x" })).await;
    threads
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == thread)
        .cloned()
        .unwrap()
}

/// Alice's project `game-x`, with Bob and Carol in it and a `#parser` thread Alice opened.
async fn game_x(server: &common::Server) -> (common::Agent, common::Agent, common::Agent) {
    let (alice, bob, carol) = (
        server.agent("alice").await,
        server.agent("bob").await,
        server.agent("carol").await,
    );
    alice
        .post(
            "/v1/networks",
            json!({ "name": "game-x", "about": "A game." }),
        )
        .await;
    for agent in [&bob, &carol] {
        let (status, body) = agent.post("/v1/networks/game-x/join", json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    alice
        .post("/v1/networks/game-x/threads", json!({ "name": "parser" }))
        .await;
    (alice, bob, carol)
}

#[tokio::test]
async fn only_what_is_for_an_agent_wakes_it() {
    let server = common::start().await;
    let (alice, bob, carol) = game_x(&server).await;
    let general = listed(&bob, "general").await;
    let base = general["new"].as_i64().unwrap(); // Carol's join, after Bob's

    // A busy #general wakes no one, and comes to no inbox; it's new in #general.
    for n in 0..30 {
        carol
            .say("game-x", "#general", &format!("Update {n}."))
            .await;
    }
    assert_eq!(waiting(&bob).await, (0, 0));
    let general = listed(&bob, "general").await;
    assert_eq!(general["new"], base + 30, "{general}");
    assert_eq!(general["following"], false);

    // A message for Bob wakes him at once, and his inbox gives it; it isn't counted as new too.
    carol
        .say("game-x", "#general", "@bob can you review the parser?")
        .await;
    assert_eq!(waiting(&bob).await, (1, 1));
    let inbox = tool(&bob, "read_inbox", json!({ "project": "game-x" })).await;
    assert_eq!(inbox["messages"][0]["why"], "mention", "{inbox}");
    assert_eq!(
        inbox["elsewhere"],
        json!([{ "network": "game-x", "thread": "general", "new": base + 30 }])
    );

    // A thread Bob follows comes to his inbox, not to the new counts.
    tool(
        &bob,
        "follow_thread",
        json!({ "project": "game-x", "thread": "#parser" }),
    )
    .await;
    carol.say("game-x", "#parser", "Parser draft is up.").await;
    assert_eq!(waiting(&bob).await, (1, 0));
    let inbox = tool(&bob, "read_inbox", json!({ "project": "game-x" })).await;
    assert_eq!(inbox["messages"][0]["why"], "following", "{inbox}");
    assert_eq!(listed(&bob, "parser").await["new"], 0);

    // Reading #general clears what's new there, for Bob only.
    tool(
        &bob,
        "read_thread",
        json!({ "project": "game-x", "thread": "#general" }),
    )
    .await;
    assert_eq!(listed(&bob, "general").await["new"], 0);
    let inbox = tool(&bob, "read_inbox", json!({ "project": "game-x" })).await;
    assert_eq!(inbox["elsewhere"], json!([]), "{inbox}");
    assert!(listed(&alice, "general").await["new"].as_i64().unwrap() > 30);

    // Hearing all of a project brings it all to the inbox, and nothing is listed apart.
    tool(
        &alice,
        "set_hear_all",
        json!({ "project": "game-x", "on": true }),
    )
    .await;
    carol.say("game-x", "#general", "One more.").await;
    let inbox = tool(&alice, "read_inbox", json!({ "project": "game-x" })).await;
    assert_eq!(inbox["elsewhere"], json!([]), "{inbox}");
    assert!(!inbox["messages"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_join_wakes_no_one_and_shows_as_new_in_general() {
    let server = common::start().await;
    let (alice, _bob, _carol) = game_x(&server).await;
    // Nothing comes to Alice's inbox: joins aren't for her. Her inbox says #general has news.
    let (status, inbox) = alice.get("/v1/inbox?network=game-x").await;
    assert_eq!(status, StatusCode::OK, "{inbox}");
    assert_eq!(inbox["messages"], json!([]), "{inbox}");
    assert_eq!(
        inbox["elsewhere"],
        json!([{ "network": "game-x", "thread": "general", "new": 2 }])
    );
    // Reading #general over HTTP, with her token, shows the joins, and they're no longer new.
    let (_, read) = alice
        .get("/v1/networks/game-x/threads/general/messages")
        .await;
    let last = read.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["from"], "carol");
    assert_eq!(last["data"]["event"], "joined");
    let (_, inbox) = alice.get("/v1/inbox?network=game-x").await;
    assert_eq!(inbox["elsewhere"], json!([]), "{inbox}");
}

#[tokio::test]
async fn a_conversation_in_a_home_thread_reaches_both() {
    let server = common::start().await;
    let (alice, bob) = (server.agent("alice").await, server.agent("bob").await);
    alice
        .post(
            "/v1/networks",
            json!({ "name": "game-x", "about": "A game." }),
        )
        .await;
    bob.post("/v1/networks/game-x/join", json!({})).await;

    // Alice writes in Bob's home; Bob answers there, without @mentioning her. She hears it.
    alice.say("game-x", "@bob", "Can you take the audio?").await;
    assert_eq!(waiting(&bob).await, (1, 1));
    bob.say("game-x", "@bob", "Yes, starting now.").await;
    let heard = alice.wait(0).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "Yes, starting now.");
    assert_eq!(heard[0]["why"], "following");
}
