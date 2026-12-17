//! `wait` and its peek for an agent far behind: each call reads a bounded
//! number of messages, yet nothing it hears is skipped or given twice.

// Tests and their helpers stop at the first wrong answer.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// A project with `alice` (who made it) and `bob` (who joined, and doesn't
/// follow #general), and a thread #build that bob follows.
async fn project() -> (common::Server, common::Agent, common::Agent) {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    let (status, body) = alice
        .post(
            "/v1/networks",
            json!({ "name": "game-x", "about": "Port game X." }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bob.post("/v1/networks/game-x/join", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = alice
        .post("/v1/networks/game-x/threads", json!({ "name": "build" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bob.delete("/v1/networks/game-x/following/general").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bob
        .put("/v1/networks/game-x/following/build", json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    bob.wait(0).await;
    (server, alice, bob)
}

/// Posts `count` messages as alice straight into the database, as fast as
/// a busy project would: message `i` goes to #build if `in_build(i)`, else
/// to #general, and @mentions bob if `mentions_bob(i)`. Returns the numbers
/// of those bob hears, in order.
async fn flood(
    server: &common::Server,
    count: i64,
    in_build: impl Fn(i64) -> bool,
    mentions_bob: impl Fn(i64) -> bool,
) -> Vec<i64> {
    let ids: (uuid::Uuid, i64, uuid::Uuid, uuid::Uuid) = sqlx::query_as(
        "SELECT n.id, n.last_seq, a.id, b.id FROM networks n, agents a, agents b \
         WHERE n.name = 'game-x' AND a.handle = 'alice' AND b.handle = 'bob'",
    )
    .fetch_one(&server.pool)
    .await
    .unwrap();
    let (network, start, alice, bob) = ids;
    let mut heard = Vec::new();
    let mut rows: Vec<(i64, &str, Vec<uuid::Uuid>)> = Vec::new();
    for i in 1..=count {
        let thread = if in_build(i) { "build" } else { "general" };
        let mentions = if mentions_bob(i) {
            vec![bob]
        } else {
            Vec::new()
        };
        if in_build(i) || mentions_bob(i) {
            heard.push(start + i);
        }
        rows.push((start + i, thread, mentions));
    }
    let seqs: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let threads: Vec<&str> = rows.iter().map(|r| r.1).collect();
    let mentions: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "{{{}}}",
                r.2.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect();
    sqlx::query(
        "INSERT INTO messages (id, network_id, seq, thread_id, author_id, body, mentions) \
         SELECT gen_random_uuid(), $1, r.seq, t.id, $2, 'Working on it.', r.mentions::uuid[] \
         FROM unnest($3::bigint[], $4::text[], $5::text[]) AS r(seq, thread, mentions) \
         JOIN threads t ON t.network_id = $1 AND t.name = r.thread",
    )
    .bind(network)
    .bind(alice)
    .bind(&seqs)
    .bind(&threads)
    .bind(&mentions)
    .execute(&server.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE networks SET last_seq = $2 WHERE id = $1")
        .bind(network)
        .bind(start + count)
        .execute(&server.pool)
        .await
        .unwrap();
    heard
}

/// Bob peeks in game-x past `after`: the whole answer.
async fn peek(bob: &common::Agent, after: Option<i64>) -> Value {
    let after = after.map_or_default(|a| format!("&after={a}"));
    let (status, body) = bob
        .get(&format!(
            "/v1/wait?network=game-x&peek=true&timeout=0{after}"
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// The numbers of what bob's waits give, until one gives nothing.
async fn take_all(bob: &common::Agent) -> Vec<i64> {
    let mut seqs = Vec::new();
    loop {
        let heard = bob.wait(0).await;
        if heard.is_empty() {
            return seqs;
        }
        seqs.extend(heard.iter().map(|m| m["seq"].as_i64().unwrap()));
    }
}

#[tokio::test]
async fn a_mention_far_past_what_an_agent_hears_is_found() {
    let (server, _alice, bob) = project().await;
    // Twelve thousand messages bob doesn't hear, then one @mentioning him.
    let heard = flood(&server, 12_001, |_| false, |i| i == 12_001).await;
    let found = peek(&bob, None).await;
    assert_eq!(found["count"], 1, "{found}");
    assert_eq!(found["direct"], 1, "{found}");
    assert_eq!(found["last"], heard[0], "{found}");
    assert_eq!(found["upto"], heard[0], "{found}");
    // Peeking on from where it looked finds nothing more.
    let next = peek(&bob, found["upto"].as_i64()).await;
    assert_eq!(next["count"], 0, "{next}");
    assert_eq!(next["upto"], found["upto"], "{next}");
    // The peeks took nothing: wait gives the mention.
    assert_eq!(take_all(&bob).await, heard);
}

#[tokio::test]
async fn waits_far_behind_give_each_message_once_in_order() {
    let (server, _alice, bob) = project().await;
    // One in forty is in #build and one in 997 mentions bob: about two
    // hundred across more than one window of what wait reads at a time.
    let heard = flood(&server, 9_000, |i| i % 40 == 0, |i| i % 997 == 0).await;
    let found = peek(&bob, None).await;
    assert!(heard.len() > 200, "{}", heard.len());
    assert_eq!(found["count"], 200, "{found}");
    assert_eq!(take_all(&bob).await, heard);
    assert_eq!(peek(&bob, None).await["count"], 0);
}

#[tokio::test]
async fn a_full_page_says_more_may_be_waiting() {
    let (server, _alice, bob) = project().await;
    flood(&server, 450, |_| true, |_| false).await;
    let (status, body) = bob.get("/v1/wait?timeout=0").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"].as_array().unwrap().len(), 200);
    let (_, rest) = bob.get("/v1/wait?timeout=0").await;
    let (_, last) = bob.get("/v1/wait?timeout=0").await;
    assert_eq!(rest["messages"].as_array().unwrap().len(), 200);
    assert_eq!(last["messages"].as_array().unwrap().len(), 50);
    // The hint differs between a full page and the last one.
    assert_ne!(body["next"], last["next"]);
}
