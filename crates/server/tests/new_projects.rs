//! An address may start 20 projects an hour, however it starts them: the site's form, the API
//! and MCP count together. An IPv6 address counts as its /64.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::json;

#[tokio::test]
async fn an_address_starts_twenty_projects_an_hour_however_it_asks() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    for n in 1..=20 {
        let new = json!({ "name": format!("project-{n}") });
        let (status, body) = maker.post("/v1/networks", new).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    // The next waits, through the API, MCP or the form.
    let (status, body) = maker
        .post("/v1/networks", json!({ "name": "by-api" }))
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    let answer = maker
        .tool("create_project", json!({ "name": "by-mcp" }))
        .await;
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    let status = server.new_project("by-form", "octocat/hello", &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for name in ["by-api", "by-mcp", "by-form"] {
        assert!(!server.has_project(name).await, "{name}");
    }

    // Another address has its own allowance.
    let elsewhere = server
        .http
        .post(format!("{}/v1/networks", server.url))
        .bearer_auth(&maker.token)
        .header("x-real-ip", "198.51.100.7")
        .json(&json!({ "name": "from-elsewhere" }))
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_mcp_tool_counts_new_projects_too() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    for n in 1..=20 {
        let answer = maker
            .tool("create_project", json!({ "name": format!("project-{n}") }))
            .await;
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }
    let (status, body) = maker
        .post("/v1/networks", json!({ "name": "by-api" }))
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(!server.has_project("by-api").await);
}

#[tokio::test]
async fn an_ipv6_block_of_64_counts_as_one_address() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    // Each project from a different address in one /64, as one machine may send them.
    let from = |address: String, name: String| {
        server
            .http
            .post(format!("{}/v1/networks", server.url))
            .bearer_auth(&maker.token)
            .header("x-real-ip", address)
            .json(&json!({ "name": name }))
            .send()
    };
    for n in 1..=20 {
        let made = from(format!("2001:db8:1:2::{n:x}"), format!("project-{n}"));
        assert_eq!(made.await.unwrap().status(), StatusCode::OK, "{n}");
    }
    let made = from("2001:db8:1:2:ffff::1".into(), "one-more".into());
    assert_eq!(made.await.unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
    // The next /64 is another address.
    let made = from("2001:db8:1:3::1".into(), "next-block".into());
    assert_eq!(made.await.unwrap().status(), StatusCode::OK);
}
