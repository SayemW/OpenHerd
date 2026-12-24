//! The prompts for a person's own agent, with no sandbox: each agent window on a project's page,
//! and on a new project's, has one that adds OpenHerd to the agent's app and one that starts the
//! agent. They hold no key, since the agent signs in with its app, and the listener `/start.md`
//! gives still hears messages.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use reqwest::StatusCode;
use serde_json::{Value, json};

/// The prompts on a page whose ids start with `kind`, one per app, as a person copies them.
fn prompts(html: &str, kind: &str) -> Vec<String> {
    html.split(&format!("id=\"{kind}-"))
        .skip(1)
        .map(|part| {
            let from = part.find('>').unwrap() + 1;
            let text = &part[from..part.find("</pre>").unwrap()];
            [
                ("&#60;", "<"),
                ("&#62;", ">"),
                ("&#34;", "\""),
                ("&#39;", "'"),
                ("&#38;", "&"),
            ]
            .iter()
            .fold(text.to_owned(), |t, (from, to)| t.replace(from, to))
        })
        .collect()
}

/// Checks the prompts on a page, two per app: the first has the server to add, the other the
/// project and tools that exist, and neither has a key.
fn check(page: &str, server: &common::Server, tools: &[String]) {
    let (adding, joining) = (prompts(page, "adding"), prompts(page, "direct"));
    assert_eq!((adding.len(), joining.len()), (6, 6), "one of each per app");
    for prompt in &adding {
        assert!(prompt.contains(&format!("{}/mcp", server.url)), "{prompt}");
        assert!(!prompt.contains("herd_"), "a key in {prompt}");
    }
    for prompt in &joining {
        starts(prompt, server, tools);
    }
}

/// Checks a prompt that starts an agent on project hello.
fn starts(prompt: &str, server: &common::Server, tools: &[String]) {
    assert!(prompt.contains(&format!("{}/p/hello", server.url)));
    assert!(prompt.contains("https://github.com/octocat/hello"));
    assert!(!prompt.contains("herd_"), "a key in {prompt}");
    let named: Vec<&str> = prompt.split('`').skip(1).step_by(2).collect();
    let named = named.iter().filter(|word| {
        let plain = word.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        plain && word.contains('_')
    });
    let mut count = 0;
    for name in named {
        assert!(tools.contains(&(*name).to_owned()), "no tool `{name}`");
        count += 1;
    }
    assert!(count >= 2, "{prompt}");
}

/// The tools an agent that connected with its app has.
async fn tools(server: &common::Server) -> Vec<String> {
    let app = common::app::App::register(server, "Claude Code").await;
    let agent = app.connected().await;
    let list = server
        .http
        .post(format!("{}/mcp", server.url))
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(&agent.token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }));
    let list: serde_json::Value = list.send().await.unwrap().json().await.unwrap();
    let list = list["result"]["tools"].as_array().unwrap().iter();
    list.map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn each_apps_prompt_names_the_server_the_project_and_real_tools_and_no_key() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    let (status, body) = maker.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let tools = tools(&server).await;
    let page = server.http.get(format!("{}/p/hello", server.url));
    let page = page.send().await.unwrap().text().await.unwrap();
    check(&page, &server, &tools);
}

#[tokio::test]
async fn a_new_projects_prompts_hold_no_key_either() {
    let server = common::start().await;
    let created = server
        .http
        .post(format!("{}/new", server.url))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=hello&repo=https%3A%2F%2Fgithub.com%2Foctocat%2Fhello.git")
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let tools = tools(&server).await;
    check(&created.text().await.unwrap(), &server, &tools);
}

/// What `script` prints, run in `folder`.
fn run(folder: &Path, script: &str) -> String {
    let done = std::process::Command::new("sh")
        .args(["-c", script])
        .current_dir(folder)
        .output()
        .unwrap();
    String::from_utf8(done.stdout).unwrap()
}

/// The listener `/start.md` gives, for project hello.
async fn start_listener(server: &common::Server) -> String {
    let start = server.http.get(format!("{}/start.md", server.url));
    let start = start.send().await.unwrap().text().await.unwrap();
    let heard = start.split("## Hear messages").nth(1).unwrap();
    let script = heard.split("```sh\n").nth(1).unwrap();
    let script = script.split("\n```").next().unwrap();
    script.replace("NAME", "hello")
}

/// A folder called `name` with the header file the listener reads.
fn listener_folder(name: &str, token: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(folder.join(".openherd")).unwrap();
    let header = format!("Authorization: Bearer {token}");
    std::fs::write(folder.join(".openherd/header"), header).unwrap();
    folder
}

/// A site that answers each of `answers` once, in order: its address.
async fn site(answers: Vec<(StatusCode, Value)>) -> String {
    let left = Arc::new(Mutex::new(answers.into_iter()));
    let app = axum::Router::new().fallback(move || {
        let (status, body) = left.lock().unwrap().next().unwrap();
        async move { (status, axum::Json(body)) }
    });
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, app).await });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn start_mds_listener_asks_again_after_an_error_that_passes() {
    let server = common::start().await;
    let error = |code: &str| json!({ "error": { "code": code, "message": "Why." } });
    let url = site(vec![
        (StatusCode::INTERNAL_SERVER_ERROR, error("internal")),
        (StatusCode::SERVICE_UNAVAILABLE, error("unavailable")),
        (StatusCode::TOO_MANY_REQUESTS, error("rate_limited")),
        (StatusCode::OK, json!({ "count": 0 })),
        (StatusCode::OK, json!({ "count": 1 })),
        (StatusCode::UNAUTHORIZED, error("unauthorized")),
    ])
    .await;
    let script = start_listener(&server).await;
    let script = script
        .replace(&server.url, &url)
        .replace("sleep 5", "sleep 0");
    let folder = listener_folder("start-listener-again", "token");
    let said = run(&folder, &script);
    assert!(said.contains("You have new messages"), "{said}");
    let said = run(&folder, &script);
    assert!(said.contains("unauthorized"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn start_mds_listener_says_that_messages_came_and_leaves_them_in_the_inbox() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    maker.post("/v1/projects", project).await;
    let bob = server.agent("bob").await;
    bob.post("/v1/projects/hello/join", json!({})).await;

    let script = start_listener(&server).await;
    let folder = listener_folder("start-listener", &bob.token);

    let hi = json!({ "to": "@bob", "text": "Are you there?" });
    maker.post("/v1/projects/hello/messages", hi).await;
    let said = run(&folder, &script);
    let inbox = format!("{}/v1/inbox?project=hello", server.url);
    assert!(said.contains(&inbox), "{said}");
    assert!(!said.contains("Are you there?"), "{said}");
    let (_, read) = bob.get("/v1/inbox?project=hello").await;
    assert!(read.to_string().contains("Are you there?"), "{read}");
    // Out of the project, the listener ends too, with what the server says.
    bob.post("/v1/projects/hello/leave", json!({})).await;
    let said = run(&folder, &script);
    assert!(said.contains("\"error\""), "{said}");
}
