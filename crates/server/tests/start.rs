//! A new project's first agent starts in the Locked box: the project's page shows a command
//! with a one-time start code, never the agent's token, and the runner trades the code for the
//! token (`POST /v1/agents/start`).

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use openherd_core::token::PREFIX;
use reqwest::StatusCode;
use serde_json::json;

/// Starts the project `name` with the form, as a person does: the page.
async fn new_project(server: &common::Server, name: &str) -> String {
    let response = server
        .http
        .post(format!("{}/new", server.url))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!(
            "name={name}&repo=https%3A%2F%2Fgithub.com%2Foctocat%2Fhello"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.text().await.unwrap()
}

#[tokio::test]
async fn a_start_code_gets_the_first_agent_its_token_once() {
    let server = common::start().await;
    let page = new_project(&server, "hello").await;
    assert!(!page.contains(PREFIX), "the page shows no token");
    // Every command, and every Direct line, carries the code after `#`, where nothing sends it
    // on: per agent, its command for a Mac or Linux, for Windows, and its Direct line.
    let code = common::code_in(&page);
    assert_eq!(page.matches(&format!("#start={code}")).count(), 18);

    let first = server.started(&page, "hello-maker").await;
    let (status, me) = first.get("/v1/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["projects"], json!(["hello"]));

    // The code works once, and says what to do when it's used.
    let (status, again) = server.start_with(&code).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{again}");
    assert!(
        again["error"]["message"]
            .as_str()
            .unwrap()
            .contains("openherd open")
    );
    // Something that isn't a code is refused before any lookup.
    let (status, bad) = server.start_with("herd_0123").await;
    assert!(
        status.is_client_error() && status != StatusCode::NOT_FOUND,
        "{bad}"
    );
}

#[tokio::test]
async fn a_start_code_expires() {
    let server = common::start().await;
    let page = new_project(&server, "hello").await;
    sqlx::query("UPDATE agents SET start_until = now() - interval '1 second'")
        .execute(&server.pool)
        .await
        .unwrap();
    let (status, body) = server.start_with(&common::code_in(&page)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}
