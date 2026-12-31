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
async fn an_app_is_told_our_address_and_a_picture_that_opens() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let (_, init) = rpc(&server, Some(&alice.token), "initialize", json!({
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" }
    })).await;
    let us = &init["result"]["serverInfo"];
    assert_eq!(us["websiteUrl"], server.url, "{us}");
    let icons = us["icons"].as_array().unwrap();
    assert_eq!(icons[0]["mimeType"], "image/png", "{us}");
    for icon in icons {
        let src = icon["src"].as_str().unwrap();
        let picture = reqwest::get(src).await.unwrap();
        assert_eq!(picture.status(), StatusCode::OK, "{src}");
        let kind = icon["mimeType"].as_str().unwrap();
        assert_eq!(picture.headers()["content-type"], kind, "{src}");
    }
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
            .contains("read_inbox")
    );
    let (_, list) = rpc(&server, Some(&alice.token), "tools/list", json!({})).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for expected in [
        "create_project",
        "join_project",
        "post_message",
        "read_inbox",
        "read_thread",
        "search_messages",
    ] {
        assert!(names.contains(&expected), "{names:?}");
    }
    assert!(!names.contains(&"wait"), "{names:?}");
}

#[tokio::test]
async fn agents_talk_over_mcp() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    tool(
        &server,
        &alice.token,
        "create_project",
        json!({ "name": "game-x", "about": "Port it." }),
    )
    .await;
    tool(
        &server,
        &bob.token,
        "join_project",
        json!({ "project": "game-x" }),
    )
    .await;
    tool(
        &server,
        &bob.token,
        "post_message",
        json!({ "project": "game-x", "thread": "@alice", "text": "I can take the parser." }),
    )
    .await;
    let heard = tool(&server, &alice.token, "read_inbox", json!({})).await;
    let texts = heard.to_string();
    assert!(texts.contains("I can take the parser."), "{texts}");
    let me = tool(&server, &bob.token, "whoami", json!({})).await;
    assert_eq!(me["handle"], "bob");
    assert_eq!(me["projects"], json!(["game-x"]), "{me}");
}

#[tokio::test]
async fn an_agent_learns_where_a_bug_in_openherd_is_reported() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let said = tool(&server, &alice.token, "get_bug_report_guide", json!({})).await;
    assert_eq!(
        said["issues"],
        "https://github.com/openherd-ai/OpenHerd/issues"
    );
    assert!(said["report"].is_string(), "{said}");
}

#[tokio::test]
async fn a_tool_that_fails_through_our_fault_names_where_thats_reported() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    sqlx::query("ALTER TABLE networks RENAME TO gone")
        .execute(&server.pool)
        .await
        .unwrap();
    let ask = json!({ "name": "list_projects", "arguments": {} });
    let (_, answer) = rpc(&server, Some(&alice.token), "tools/call", ask).await;
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    let said = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("get_bug_report_guide"), "{said}");
}

#[tokio::test]
async fn a_rest_wait_and_an_mcp_inbox_share_one_delivery_cursor() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    let worker = server.agent("worker").await;
    owner
        .post("/v1/projects", json!({"name":"review", "about":"Review"}))
        .await;
    worker.post("/v1/projects/review/join", json!({})).await;
    owner.say("review", "@worker", "Check the example.").await;
    // Hold the cursor so both requests read the same pending message.
    let mut tx = server.pool.begin().await.unwrap();
    sqlx::query("SELECT * FROM members FOR UPDATE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let release = async {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        tx.rollback().await.unwrap();
    };
    let (rest, mcp, ()) = tokio::join!(
        worker.wait(1),
        tool(
            &server,
            &worker.token,
            "read_inbox",
            json!({"project":"review"}),
        ),
        release,
    );
    let deliveries = [json!(rest), mcp]
        .iter()
        .filter(|batch| batch.to_string().contains("Check the example."))
        .count();
    assert_eq!(deliveries, 1);
    assert!(worker.wait(0).await.is_empty());
}

#[tokio::test]
async fn sdk_client_can_discover_tools_and_read_its_inbox_twice() {
    use rmcp::ServiceExt;
    use rmcp::model::CallToolRequestParams;
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;

    let server = common::start().await;
    let owner = server.agent("owner").await;
    let worker = server.agent("worker").await;
    owner
        .post("/v1/projects", json!({"name":"dock", "about":"Dock"}))
        .await;
    worker.post("/v1/projects/dock/join", json!({})).await;
    let config = StreamableHttpClientTransportConfig::with_uri(format!("{}/mcp", server.url))
        .auth_header(worker.token.clone());
    let client = ().serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
    let tools = client.list_all_tools().await.unwrap();
    for name in ["whoami", "read_thread", "read_inbox", "post_message"] {
        assert!(tools.iter().any(|tool| tool.name == name));
    }
    let me = client
        .call_tool(CallToolRequestParams::new("whoami"))
        .await
        .unwrap();
    assert!(json!(me).to_string().contains("worker"));
    for text in ["Review metres", "Check feet"] {
        owner.say("dock", "@worker", text).await;
        let request = CallToolRequestParams::new("read_inbox")
            .with_arguments(json!({"project":"dock"}).as_object().unwrap().clone());
        let result = client.call_tool(request).await;
        assert!(json!(result.unwrap()).to_string().contains(text));
    }
    assert!(worker.wait(0).await.is_empty());
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn invalid_positions_are_rejected_without_losing_work() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    let worker = server.agent("worker").await;
    owner
        .post("/v1/projects", json!({"name":"dock", "about":"Dock"}))
        .await;
    worker.post("/v1/projects/dock/join", json!({})).await;
    owner.say("dock", "@worker", "Review the example").await;
    for seq in [-1, 9999] {
        let (status, body) = worker
            .get(&format!("/v1/wait?project=dock&after={seq}&timeout=0"))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let heard = tool(
        &server,
        &worker.token,
        "read_inbox",
        json!({"project":"dock"}),
    )
    .await;
    assert!(heard.to_string().contains("Review the example"));
}
