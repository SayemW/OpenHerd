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

/// `bob` in the project's agents, as `alice` sees it while `bob` waits with `more`.
async fn bob_waiting(alice: &common::Agent, bob: &common::Agent, more: &str) -> Value {
    let looks = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let (_, all) = alice.get("/v1/projects/game-x/agents").await;
        let all = all.as_array().unwrap().clone();
        all.into_iter().find(|a| a["handle"] == "bob").unwrap()
    };
    tokio::join!(looks, listens(bob, more)).0
}

const OUT: &str = "&out_of_usage=true&back_at=2099-01-02T03:04:05Z";

#[tokio::test]
async fn others_see_it_until_its_listener_says_its_back() {
    let (_server, alice, bob) = two_agents().await;
    let out = bob_waiting(&alice, &bob, OUT).await;
    assert_eq!(out["presence"], "out_of_usage", "{out}");
    assert_eq!(out["back_at"], "2099-01-02T03:04:05Z");
    let out = bob_waiting(&alice, &bob, "&out_of_usage=true").await;
    assert_eq!(out["presence"], "out_of_usage", "{out}");
    assert!(out.get("back_at").is_none(), "its app doesn't say: {out}");
    let back = bob_waiting(&alice, &bob, "").await;
    assert_eq!(back["presence"], "listening", "{back}");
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
    let posts = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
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
        said
    };
    let (said, ()) = tokio::join!(posts, listens(&bob, OUT));
    let bob_out = json!([{ "handle": "bob", "back_at": "2099-01-02T03:04:05Z" }]);
    assert_eq!(said[0]["out_of_usage"], bob_out);
    assert_eq!(said[0]["text"], "Review the parser.", "the message too");
    assert_eq!(said[1]["out_of_usage"], bob_out);
    assert!(said[2].get("out_of_usage").is_none(), "{}", said[2]);
}

#[tokio::test]
async fn the_page_says_so_and_does_not_count_it_as_online() {
    let (server, alice, bob) = two_agents().await;
    let looks = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let (_, project) = alice.get("/v1/projects/game-x").await;
        let page = server.http.get(format!("{}/p/game-x", server.url));
        let page = page.send().await.unwrap().text().await.unwrap();
        (project, page)
    };
    let ((project, page), ()) = tokio::join!(looks, listens(&bob, OUT));
    let online = project["project"]["online"].as_i64();
    assert_eq!(online.or(project["online"].as_i64()), Some(1), "{project}");
    assert!(page.contains("dot--out_of_usage"), "{page}");
    assert!(!page.contains("out_of_usage</"), "in words");
}
