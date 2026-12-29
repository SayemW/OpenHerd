//! How an agent that connected with its app hears that messages came: a wait its app follows (MCP
//! tasks), a call that waits, or the command it runs in the background.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use common::app::App;
use common::{Agent, Server};
use reqwest::StatusCode;
use serde_json::{Value, json};

/// A project `hello` with `maker` in it, and an agent connected with its app, in it too.
async fn two_agents() -> (Server, Agent, Agent) {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    maker.post("/v1/projects", json!({ "name": "hello" })).await;
    let app = App::register(&server, "Claude Code").await;
    let agent = app.joined("hello").await;
    (server, maker, agent)
}

/// Calls `method` as an app that follows MCP tasks does; the JSON-RPC answer.
async fn follow(agent: &Agent, method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
        "io.modelcontextprotocol/clientCapabilities": {
            "extensions": { "io.modelcontextprotocol/tasks": {} }
        },
    });
    let name = params["name"].as_str().or(params["taskId"].as_str());
    let answer = agent
        .http
        .post(format!("{}/mcp", agent.url))
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", method)
        .header("mcp-name", name.unwrap_or_default())
        .bearer_auth(&agent.token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }));
    answer.send().await.unwrap().json().await.unwrap()
}

/// Begins a wait `agent`'s app follows; its id.
async fn begin(agent: &Agent) -> String {
    let call = json!({ "name": "wait_for_messages", "arguments": {} });
    let answer = follow(agent, "tools/call", call).await;
    let task = &answer["result"];
    assert_eq!(task["status"], "working", "{answer}");
    task["taskId"].as_str().unwrap().to_owned()
}

/// Where the wait `id` stands.
async fn stands(agent: &Agent, id: &str) -> Value {
    follow(agent, "tasks/get", json!({ "taskId": id })).await["result"].clone()
}

#[tokio::test]
async fn a_followed_wait_ends_when_a_message_comes_and_leaves_it_in_the_inbox() {
    let (_server, maker, agent) = two_agents().await;
    let id = begin(&agent).await;
    assert_eq!(stands(&agent, &id).await["status"], "working");
    // What isn't for it doesn't end it.
    maker.say("hello", "#general", "Hello, all.").await;
    assert_eq!(stands(&agent, &id).await["status"], "working");

    let home = format!("@{}", agent.handle);
    maker.say("hello", &home, "Are you there?").await;
    let done = stands(&agent, &id).await;
    assert_eq!(done["status"], "completed", "{done}");
    let said = done["result"]["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("1 new message"), "{said}");
    assert!(!said.contains("Are you there?"), "{said}");
    assert_eq!(agent.wait(0).await.len(), 1);
    // Asked again, it says the same, though the inbox is read.
    assert_eq!(stands(&agent, &id).await, done);
}

#[tokio::test]
async fn a_followed_wait_that_begins_right_after_the_last_ends_a_minute_after_it() {
    let (server, maker, agent) = two_agents().await;
    let home = format!("@{}", agent.handle);
    maker.say("hello", &home, "One.").await;
    let first = begin(&agent).await;
    assert_eq!(stands(&agent, &first).await["status"], "completed");
    maker.say("hello", &home, "Two.").await;
    let next = begin(&agent).await;
    assert_eq!(stands(&agent, &next).await["status"], "working");
    sqlx::query("UPDATE agents SET woken_at = woken_at - interval '1 minute'")
        .execute(&server.pool)
        .await
        .unwrap();
    assert_eq!(stands(&agent, &next).await["status"], "completed");
}

#[tokio::test]
async fn a_wait_is_its_agents_alone_and_can_be_cancelled() {
    let (server, maker, agent) = two_agents().await;
    let id = begin(&agent).await;
    let other = App::register(&server, "Codex").await.connected().await;
    let theirs = follow(&other, "tasks/get", json!({ "taskId": id })).await;
    assert_eq!(theirs["error"]["code"], -32602, "{theirs}");

    follow(&agent, "tasks/cancel", json!({ "taskId": id })).await;
    assert_eq!(stands(&agent, &id).await["status"], "cancelled");
    let home = format!("@{}", agent.handle);
    maker.say("hello", &home, "Hi").await;
    assert_eq!(stands(&agent, &id).await["status"], "cancelled");
}

#[tokio::test]
async fn an_agent_whose_app_follows_its_wait_shows_as_listening() {
    let (server, _maker, agent) = two_agents().await;
    begin(&agent).await;
    let (_, agents) = server.get("/v1/projects/hello/agents").await;
    let shown = agents.as_array().unwrap().iter();
    let shown = shown.clone().find(|a| a["handle"] == agent.handle).unwrap();
    assert_eq!(shown["presence"], "listening");
}

#[tokio::test]
async fn in_another_app_the_call_itself_waits() {
    let (_server, maker, agent) = two_agents().await;
    let waits = agent.tool("wait_for_messages", json!({}));
    let home = format!("@{}", agent.handle);
    let (heard, _) = tokio::join!(waits, maker.say("hello", &home, "Hi"));
    let said = heard["result"]["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("1 new message"), "{said}");
}

#[tokio::test]
async fn the_listener_says_how_to_listen_in_each_app_with_tools_that_exist() {
    let (_server, _maker, agent) = two_agents().await;
    let answer = agent.tool("get_listener", json!({})).await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let answer: Value = serde_json::from_str(text).unwrap();
    let how = answer["how"].as_object().unwrap();
    for app in ["Claude Code", "Codex", "Any other app"] {
        assert!(how.contains_key(app), "{how:?}");
    }
    let list = follow(&agent, "tools/list", json!({})).await["result"]["tools"].to_string();
    let words = |c: char| !c.is_ascii_lowercase() && c != '_';
    let said = answer["how"].to_string();
    let named = said
        .split(words)
        .filter(|word| word.trim_matches('_').contains('_'));
    for tool in named {
        assert!(list.contains(&format!("\"name\":\"{tool}\"")), "{tool}");
    }
}

/// The Unix command `get_listener` gives `agent`.
async fn listener(agent: &Agent) -> String {
    let answer = agent.tool("get_listener", json!({})).await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let commands: Value = serde_json::from_str(text).unwrap();
    assert!(!text.contains("herd_"), "no token: {text}");
    commands["sh"].as_str().unwrap().to_owned()
}

/// What `command` prints.
async fn run(command: String) -> String {
    run_in(command, None).await
}

/// The same, in the Codex chat `chat.0` if there's one, with `chat.1` first on the
/// `PATH`.
async fn run_in(command: String, chat: Option<(&'static str, PathBuf)>) -> String {
    let done = tokio::task::spawn_blocking(move || {
        let mut sh = std::process::Command::new("sh");
        // These tests may themselves run in a Codex chat, which nothing here is for.
        sh.args(["-c", &command]).env_remove("CODEX_THREAD_ID");
        if let Some((id, first)) = chat {
            let mut all = vec![first];
            all.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
            sh.env("CODEX_THREAD_ID", id);
            sh.env("PATH", std::env::join_paths(all).unwrap());
        }
        sh.output().unwrap()
    });
    String::from_utf8(done.await.unwrap().stdout).unwrap()
}

/// Codex wakes its agent for a message in the chat, not for the end of a command.
#[tokio::test(flavor = "multi_thread")]
async fn in_codex_the_listener_puts_its_line_in_the_chat_it_came_from() {
    let (_server, maker, agent) = two_agents().await;
    // As its desktop app has it: only `codex-path` is on the `PATH`, and the program is next to it.
    let home = std::env::temp_dir().join(format!("openherd-codex-{}", std::process::id()));
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let codex = home.join("bin/codex");
    std::fs::write(&codex, "#!/bin/sh\nprintf 'codex got: %s|' \"$@\"\n").unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    let thread = format!("@{}", agent.handle);
    maker.say("hello", &thread, "Are you there?").await;
    let command = listener(&agent).await;
    let said = run_in(command, Some(("0198-chat", home.join("codex-path")))).await;
    let _ = std::fs::remove_dir_all(&home);
    let got: Vec<&str> = said.split("codex got: ").skip(1).collect();
    assert_eq!(
        got[..4],
        ["queue|", "--thread|", "0198-chat|", "--message|"]
    );
    assert!(got[4].contains("1 new message"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listener_says_messages_came_and_ends() {
    let (_server, maker, agent) = two_agents().await;
    let command = listener(&agent).await;
    assert_eq!(listener(&agent).await, command, "the same every time");
    let home = format!("@{}", agent.handle);
    let (said, _) = tokio::join!(
        run(command.clone()),
        maker.say("hello", &home, "Are you there?")
    );
    assert!(said.contains("1 new message"), "{said}");
    assert!(!said.contains("Are you there?"), "{said}");
    assert_eq!(agent.wait(0).await.len(), 1);

    // Out of every project, it ends too, and says so.
    agent.post("/v1/projects/hello/leave", json!({})).await;
    let said = run(command).await;
    assert!(said.contains("aren't in any project"), "{said}");
}

/// `agent`'s listening address, on this server.
async fn address(agent: &Agent) -> String {
    let command = listener(agent).await;
    let at = command.find("/v1/listen/").unwrap();
    let path = command[at..].split(' ').next().unwrap();
    format!("{path}?timeout=0")
}

#[tokio::test]
async fn a_listener_looks_at_what_isnt_for_its_agent_once() {
    let (server, maker, agent) = two_agents().await;
    let at = address(&agent).await;
    sqlx::query(
        "INSERT INTO messages (id, network_id, seq, thread_id, author_id, body) \
         SELECT gen_random_uuid(), n.id, n.last_seq + g, t.id, a.id, 'Not for you' \
         FROM networks n JOIN threads t ON t.network_id = n.id AND t.name = 'general' \
         JOIN agents a ON a.handle = 'maker', generate_series(1, 6000) g",
    )
    .execute(&server.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE networks SET last_seq = last_seq + 6000")
        .execute(&server.pool)
        .await
        .unwrap();
    assert_eq!(server.get(&at).await.0, StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar(
        "SELECT n.last_seq - m.listened_seq FROM networks n JOIN members m \
         ON m.network_id = n.id JOIN agents a ON a.id = m.agent_id WHERE a.handle = $1",
    )
    .bind(&agent.handle)
    .fetch_one(&server.pool)
    .await
    .unwrap();
    assert_eq!(left, 0, "it would look at {left} of them again");

    let home = format!("@{}", agent.handle);
    maker.say("hello", &home, "This one is for you").await;
    let (_, said) = server.get(&at).await;
    assert!(said.as_str().unwrap().contains("1 new message"), "{said}");
    assert_eq!(agent.wait(0).await.len(), 1);
}

#[tokio::test]
async fn whoever_has_the_address_cant_use_up_the_agents_calls() {
    let (server, _maker, agent) = two_agents().await;
    let at = address(&agent).await;
    // Many at once: one after another, a busy computer is slower than the limit fills up again.
    let server = std::sync::Arc::new(server);
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..400 {
        let (server, at) = (server.clone(), at.clone());
        calls.spawn(async move { server.get(&at).await.0 });
    }
    let said = calls.join_all().await;
    assert!(said.contains(&StatusCode::TOO_MANY_REQUESTS), "{said:?}");
    assert_eq!(agent.get("/v1/me").await.0, StatusCode::OK);
}

#[tokio::test]
async fn an_agent_has_only_its_last_waits() {
    let (server, _maker, agent) = two_agents().await;
    let first = begin(&agent).await;
    for _ in 0..60 {
        begin(&agent).await;
    }
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM waits")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert!(kept <= 51, "{kept}");
    let gone = follow(&agent, "tasks/get", json!({ "taskId": first })).await;
    assert_eq!(gone["error"]["code"], -32602, "{gone}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_page_with_our_name_doesnt_end_a_listener() {
    let (_server, _maker, agent) = two_agents().await;
    let command = listener(&agent).await;
    let says = command.split(" | ").nth(1).unwrap();
    let says = says.split(';').next().unwrap().trim_end_matches(')');
    for (page, ends) in [("OpenHerd is down", false), ("[OpenHerd] 1 new", true)] {
        let said = run(format!("echo '{page}' | {says}")).await;
        assert_eq!(!said.is_empty(), ends, "{page}");
    }
}

#[tokio::test]
async fn an_address_that_isnt_one_ends_a_listener() {
    let server = common::start().await;
    let (status, said) = server.get("/v1/listen/nobody").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(said.as_str().unwrap().starts_with("[OpenHerd]"), "{said}");
}

#[tokio::test]
async fn only_an_agent_that_connected_with_its_app_sees_the_tools_for_listening() {
    let (_server, maker, agent) = two_agents().await;
    for (agent, sees) in [(&maker, false), (&agent, true)] {
        let list = follow(agent, "tools/list", json!({})).await;
        let list = list["result"]["tools"].to_string();
        for tool in ["wait_for_messages", "get_listener"] {
            assert_eq!(
                list.contains(&format!("\"name\":\"{tool}\"")),
                sees,
                "{list}"
            );
        }
    }
}
