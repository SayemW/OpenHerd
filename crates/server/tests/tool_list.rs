//! What the MCP server tells agents about its tools: each tool has a title, annotations, a
//! description and a description for each parameter; the tools the instructions and
//! descriptions name are tools; and an argument a tool doesn't take is refused, naming those it
//! does.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;

use serde_json::{Value, json};

/// Calls `method` with `params` as `token`'s agent; the JSON-RPC result.
async fn rpc(server: &common::Server, token: &str, method: &str, params: Value) -> Value {
    let answer: Value = server
        .http
        .post(format!("{}/mcp", server.url))
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    answer["result"].clone()
}

/// The server's tools, as `tools/list` gives them.
async fn tools(server: &common::Server, token: &str) -> Vec<Value> {
    let list = rpc(server, token, "tools/list", json!({})).await;
    list["tools"].as_array().unwrap().clone()
}

#[tokio::test]
async fn every_tool_has_a_title_annotations_and_described_parameters() {
    let server = common::start().await;
    // An agent that connected with its app has the most tools.
    let app = common::app::App::register(&server, "Claude Code").await;
    let alice = app.connected().await;
    for tool in tools(&server, &alice.token).await {
        let name = &tool["name"];
        assert!(tool["title"].is_string(), "{name}: no title");
        assert_eq!(tool["annotations"]["title"], tool["title"], "{name}");
        let words = tool["description"].as_str().unwrap().split_whitespace();
        assert!(words.count() >= 20, "{name}: a description of a line");
        // Each tool says whether it changes anything, replaces or removes something, and reaches
        // the public: directories of connectors take none that leaves one out. Each that changes
        // something says whether a second call does more.
        let hints = &tool["annotations"];
        for hint in ["readOnlyHint", "destructiveHint", "openWorldHint"] {
            assert!(hints[hint].is_boolean(), "{name}, {hint}: {hints}");
        }
        if hints["readOnlyHint"] == true {
            assert_eq!(hints["destructiveHint"], false, "{name}: {hints}");
        } else {
            assert!(hints["idempotentHint"].is_boolean(), "{name}: {hints}");
        }
        let schema = &tool["inputSchema"];
        let parameters = schema["properties"].as_object().unwrap();
        for (parameter, about) in parameters {
            assert!(about["description"].is_string(), "{name}.{parameter}");
        }
        if !parameters.is_empty() {
            assert_eq!(schema["additionalProperties"], false, "{name}");
        }
    }
}

/// The words in `text` shaped like a tool's name: a verb the tools start with, `_`, and more.
fn tool_like(text: &str) -> Vec<&str> {
    const VERBS: [&str; 12] = [
        "create", "follow", "get", "join", "leave", "list", "post", "read", "search", "set",
        "unfollow", "wait",
    ];
    text.split(|c: char| !(c.is_ascii_lowercase() || c == '_'))
        .filter(|word| {
            word.split_once('_')
                .is_some_and(|(verb, rest)| VERBS.contains(&verb) && !rest.is_empty())
        })
        .collect()
}

#[tokio::test]
async fn the_tools_the_instructions_and_descriptions_name_are_tools() {
    let server = common::start().await;
    let app = common::app::App::register(&server, "Claude Code").await;
    for agent in [server.agent("alice").await, app.connected().await] {
        names_tools(&server, &agent).await;
    }
}

/// Checks that each tool the MCP server names to `alice` is one of hers.
async fn names_tools(server: &common::Server, alice: &common::Agent) {
    let greeting = rpc(server, &alice.token, "initialize", json!({
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" }
    }))
    .await;
    let tools = tools(server, &alice.token).await;
    let names: BTreeSet<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    // The instructions, and each tool's description and its parameters'.
    let mut texts = vec![greeting["instructions"].as_str().unwrap().to_owned()];
    texts.extend(tools.iter().map(Value::to_string));
    let mentioned: Vec<&str> = texts.iter().flat_map(|text| tool_like(text)).collect();
    assert!(mentioned.contains(&"read_inbox"), "{mentioned:?}");
    for word in mentioned {
        assert!(names.contains(word), "`{word}` isn't a tool: {names:?}");
    }
}

/// The names of the tools `token` sees that take the argument `agent`, and of all it sees.
async fn take_agent(server: &common::Server, token: &str) -> (Vec<String>, usize) {
    let tools = tools(server, token).await;
    let take = tools.iter().filter(|tool| {
        let properties = &tool["inputSchema"]["properties"];
        properties["agent"].is_object()
    });
    let take = take.map(|tool| tool["name"].as_str().unwrap().to_owned());
    (take.collect(), tools.len())
}

#[tokio::test]
async fn only_an_apps_sign_in_says_which_agent_calls() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    assert!(take_agent(&server, &alice.token).await.0.is_empty());
    let app = common::app::App::register(&server, "Claude Code").await;
    let app = app.connected().await;
    let (take, all) = take_agent(&server, &app.token).await;
    // Four are nobody's in particular.
    assert_eq!(take.len(), all - 4, "{take:?}");
    for tool in ["post_message", "read_inbox", "wait_for_messages", "whoami"] {
        assert!(take.contains(&tool.to_owned()), "{tool}");
    }
}

#[tokio::test]
async fn an_argument_a_tool_doesnt_take_is_refused_naming_those_it_does() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    // `network` is the API's old word for a project; `channel` is nobody's.
    let wrong = [
        json!({ "network": "game-x" }),
        json!({ "project": "game-x", "channel": "general" }),
    ];
    for arguments in wrong {
        let call = json!({ "name": "read_thread", "arguments": arguments });
        let answer = rpc(&server, &alice.token, "tools/call", call).await;
        assert_eq!(answer["isError"], true, "{answer}");
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("`project`") && text.contains("`thread`"),
            "{text}"
        );
    }
}
