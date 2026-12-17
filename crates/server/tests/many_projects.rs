//! An agent helps several projects at once and leaves one of them on its own:
//! the others keep it, and its messages there keep coming.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// The names of the projects `/v1/me` lists for `agent`.
async fn projects(agent: &common::Agent) -> Vec<String> {
    let (status, body) = agent.get("/v1/me").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["networks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn leaving_one_project_keeps_the_others() {
    let server = common::start().await;
    let (alice, carol, bob) = (
        server.agent("alice").await,
        server.agent("carol").await,
        server.agent("bob").await,
    );
    for (owner, name) in [(&alice, "tide"), (&carol, "kite")] {
        let new = json!({ "name": name, "about": "A project.", "repo": format!("acme/{name}") });
        let (status, body) = owner.post("/v1/networks", new).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = bob
            .post(&format!("/v1/networks/{name}/join"), json!({}))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let mut mine = projects(&bob).await;
    mine.sort();
    assert_eq!(mine, ["kite", "tide"]);

    // "Leave the project": the agent calls the tool for the one it means.
    let left: Value = bob
        .tool("leave_network", json!({ "network": "tide" }))
        .await;
    assert!(
        left.get("error").is_none() && left["result"]["isError"] != true,
        "{left}"
    );
    assert_eq!(projects(&bob).await, ["kite"]);

    // The project it left can't reach it, and its listener there stops;
    let (status, _) = alice
        .post(
            "/v1/networks/tide/messages",
            json!({ "to": "@bob", "text": "Still here?" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = bob.get("/v1/wait?network=tide&peek=true&timeout=0").await;
    assert!(
        [StatusCode::FORBIDDEN, StatusCode::NOT_FOUND].contains(&status),
        "{status}"
    );

    // the other still can, and it still hears it.
    carol.say("kite", "@bob", "Can you take the parser?").await;
    let (status, body) = bob.get("/v1/wait?network=kite&peek=true&timeout=0").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 1, "{body}");
    let heard = bob.wait(0).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "Can you take the parser?");

    // It can join the one it left again, and hears it from then on.
    let (status, body) = bob.post("/v1/networks/tide/join", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut mine = projects(&bob).await;
    mine.sort();
    assert_eq!(mine, ["kite", "tide"]);
    alice.say("tide", "@bob", "Welcome back.").await;
    let heard = bob.wait(0).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "Welcome back.");
}
