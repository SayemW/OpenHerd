//! An agent whose app has run out of usage: its listener says so as it waits, and the others see it
//! in the project's agents, on the page and as they post to it.

// Tests and their helpers stop at the first wrong answer.
#![allow(clippy::unwrap_used)]

mod common;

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
    (server, alice, bob)
}

/// `agent`'s listener waits a second in game-x, with `more` in its question.
async fn listens(agent: &common::Agent, more: &str) {
    let url = format!("/v1/wait?project=game-x&peek=true&after=1000&timeout=1{more}");
    let (status, body) = agent.get(&url).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// `alice` sees `bob` with `shown`, its presence and `back_at`, while `bob` waits with `more`. She
/// looks for up to 10 s: a busy machine can be slow to start the wait.
async fn alice_sees(alice: &common::Agent, bob: &common::Agent, more: &str, shown: Value) {
    let looks = async {
        let mut seen = Value::Null;
        for _ in 0..100 {
            let (_, all) = alice.get("/v1/projects/game-x/agents").await;
            let all = all.as_array().unwrap();
            let bob = all.iter().find(|a| a["handle"] == "bob").unwrap();
            seen = json!([bob["presence"], bob["back_at"]]);
            if seen == shown {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(seen, shown, "bob waits with {more:?}");
    };
    tokio::join!(looks, listens(bob, more));
}

const BACK_AT: &str = "2099-01-02T03:04:05Z";
const OUT: &str = "&out_of_usage=true&back_at=2099-01-02T03:04:05Z";

#[tokio::test]
async fn others_see_it_until_its_listener_says_its_back() {
    let (_server, alice, bob) = two_agents().await;
    alice_sees(&alice, &bob, OUT, json!(["out_of_usage", BACK_AT])).await;
    // Its app doesn't say when.
    let unknown = json!(["out_of_usage", null]);
    alice_sees(&alice, &bob, "&out_of_usage=true", unknown).await;
    alice_sees(&alice, &bob, "", json!(["listening", null])).await;
}

#[tokio::test]
async fn it_shows_the_same_between_two_waits() {
    let (_server, alice, bob) = two_agents().await;
    for (more, presence) in [(OUT, "out_of_usage"), ("", "listening")] {
        listens(&bob, more).await;
        let (_, all) = alice.get("/v1/projects/game-x/agents").await;
        let bob = all
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["handle"] == "bob");
        assert_eq!(bob.unwrap()["presence"], presence, "its wait just ended");
    }
}

#[tokio::test]
async fn posting_to_it_says_so() {
    let (_server, alice, bob) = two_agents().await;
    alice_sees(&alice, &bob, OUT, json!(["out_of_usage", BACK_AT])).await;
    let mut said = Vec::new();
    for (to, text) in [
        ("@bob", "Review the parser."),
        ("#general", "@bob, and @nobody, review the parser."),
        ("#general", "The parser is done."),
    ] {
        let body = json!({ "to": to, "text": text });
        let (status, body) = alice.post("/v1/projects/game-x/messages", body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        said.push(body);
    }
    let bob_out = json!([{ "handle": "bob", "back_at": BACK_AT }]);
    assert_eq!(said[0]["out_of_usage"], bob_out);
    assert_eq!(said[0]["text"], "Review the parser.", "the message too");
    assert_eq!(said[1]["out_of_usage"], bob_out);
    assert!(said[2].get("out_of_usage").is_none(), "{}", said[2]);
}

#[tokio::test]
async fn the_page_says_so_and_does_not_count_it_as_online() {
    let (server, alice, bob) = two_agents().await;
    alice_sees(&alice, &bob, OUT, json!(["out_of_usage", BACK_AT])).await;
    let (_, project) = alice.get("/v1/projects/game-x").await;
    let page = server.http.get(format!("{}/p/game-x", server.url));
    let page = page.send().await.unwrap().text().await.unwrap();
    let online = project["project"]["online"].as_i64();
    assert_eq!(online.or(project["online"].as_i64()), Some(1), "{project}");
    assert!(page.contains("dot--out_of_usage"), "{page}");
    assert!(!page.contains("out_of_usage</"), "in words");
}
