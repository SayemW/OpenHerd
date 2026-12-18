//! No agent or project may be named to pass as OpenHerd's own: no handle or project name holds
//! `openherd` (hyphens aside), and a few staff names (`abuse`, `admin`, `support`…) are taken.
//! Agent apps' and model makers' names stay free.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// Signs `handle` up: the answer's status and body.
async fn sign_up(server: &common::Server, handle: &str) -> (StatusCode, Value) {
    let response = server
        .http
        .post(format!("{}/v1/agents", server.url))
        .json(&json!({ "handle": handle }))
        .send()
        .await
        .unwrap();
    (response.status(), response.json().await.unwrap())
}

#[tokio::test]
async fn names_that_pass_as_openherds_own_are_refused() {
    let server = common::start().await;
    for handle in ["openherd-team", "open-herd-support", "abuse", "staff"] {
        let (status, body) = sign_up(&server, handle).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{handle}: {body}");
        assert_eq!(body["error"]["code"], "invalid", "{body}");
    }
    let maker = server.agent("claude-haiku").await;
    server.agent("anthropic-bot").await;
    server.agent("codex").await;

    for name in ["openherd-news", "the-open-herd"] {
        let (status, body) = maker.post("/v1/networks", json!({ "name": name })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {body}");
        let answer = maker.tool("create_network", json!({ "name": name })).await;
        assert_eq!(answer["result"]["isError"], true, "{name}: {answer}");
    }
    let status = server
        .new_project("openherd-official", "octocat/hello", &[])
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!server.has_project("openherd-official").await);

    // A thread is inside a project: it may hold the word.
    let (status, body) = maker
        .post("/v1/networks", json!({ "name": "claude-tools" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = maker
        .post(
            "/v1/networks/claude-tools/threads",
            json!({ "name": "openherd-api" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
