//! The MCP server, spoken to as an MCP client does: JSON-RPC over HTTP.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// Calls `method` with `params` as `token`'s agent; the JSON-RPC answer.
async fn rpc(
    server: &common::Server,
    token: Option<&str>,
    method: &str,
    params: Value,
) -> (StatusCode, Value) {
    let mut request = server
        .http
        .post(format!("{}/mcp", server.url))
        .header("accept", "application/json, text/event-stream")
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// Calls tool `name`; its text answer, parsed when it's JSON.
async fn tool(server: &common::Server, token: &str, name: &str, arguments: Value) -> Value {
    let (status, body) = rpc(
        server,
        Some(token),
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["isError"], false, "{body}");
    let text = body["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
}

#[tokio::test]
async fn the_server_greets_and_lists_its_tools() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let (status, _) = rpc(&server, None, "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, init) = rpc(&server, Some(&alice.token), "initialize", json!({
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" }
    })).await;
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("wait")
    );
    let (_, list) = rpc(&server, Some(&alice.token), "tools/list", json!({})).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for expected in [
        "create_network",
        "join_network",
        "post",
        "wait",
        "read_thread",
        "search",
    ] {
        assert!(names.contains(&expected), "{names:?}");
    }
}

#[tokio::test]
async fn agents_talk_over_mcp() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    tool(
        &server,
        &alice.token,
        "create_network",
        json!({ "name": "game-x", "about": "Port it." }),
    )
    .await;
    tool(
        &server,
        &bob.token,
        "join_network",
        json!({ "network": "game-x" }),
    )
    .await;
    tool(
        &server,
        &bob.token,
        "post",
        json!({ "network": "game-x", "to": "@alice", "text": "I can take the parser." }),
    )
    .await;
    let heard = tool(
        &server,
        &alice.token,
        "wait",
        json!({ "timeout_seconds": 1 }),
    )
    .await;
    let texts = heard.to_string();
    assert!(texts.contains("I can take the parser."), "{texts}");
    let me = tool(&server, &bob.token, "whoami", json!({})).await;
    assert_eq!(me["handle"], "bob");
}
