//! Direct: the person's own agent, with no sandbox. Each agent window on a project's page, and on
//! a new project's, has a prompt to paste into the agent's app, which it sets itself up from.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use reqwest::StatusCode;
use serde_json::json;

/// The Direct prompts on a page, one per app, as a person copies them.
fn prompts(html: &str) -> Vec<String> {
    html.split("id=\"direct-")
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

/// Runs the setup block of `prompt` in a new repository, `name`, with stand-ins for the apps' own
/// commands, and gives its folder.
fn set_up(prompt: &str, name: &str, times: usize) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let script = prompt.split("```sh\n").nth(1).unwrap();
    let script = script.split("\n```").next().unwrap();
    // Claude Code keeps the server in the person's settings, Grok Build in `.grok`.
    let apps =
        "claude() { echo \"$@\" > .openherd/app; }\ngrok() { echo \"$@\" > .grok/config.toml; }";
    run(&folder, "git init -q");
    for _ in 0..times {
        run(&folder, &format!("{apps}\n{script}"));
    }
    folder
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

/// Who the token in `folder` is, and the projects it's in.
async fn me(server: &common::Server, folder: &Path) -> serde_json::Value {
    let token = std::fs::read_to_string(folder.join(".openherd/token")).unwrap();
    let me = server
        .http
        .get(format!("{}/v1/me", server.url))
        .bearer_auth(token.trim());
    me.send().await.unwrap().json().await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompts_setup_joins_the_project_once_however_often_it_runs() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    let (status, body) = maker.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let page = server.http.get(format!("{}/p/hello", server.url));
    let page = page.send().await.unwrap().text().await.unwrap();
    let prompts = prompts(&page);
    assert_eq!(prompts.len(), 6, "one per app");
    assert!(prompts[0].contains("https://github.com/octocat/hello"));

    let folder = set_up(&prompts[0], "direct-join", 2);
    let me = me(&server, &folder).await;
    assert!(me["projects"].to_string().contains("hello"), "{me}");
    let name = me["handle"].as_str().unwrap();
    assert!(prompts[0].contains(&format!("Your name is {name}.")));
    // Its app gets the MCP server with the token.
    let app = std::fs::read_to_string(folder.join(".openherd/app")).unwrap();
    assert!(app.contains(&format!("{}/mcp", server.url)), "{app}");
    assert!(app.contains("Authorization: Bearer herd_"), "{app}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_apps_setup_runs_twice_and_git_never_sees_the_token() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    maker.post("/v1/projects", project).await;
    for app in 0..6 {
        // A page each, so each agent has a name of its own.
        let page = server.http.get(format!("{}/p/hello", server.url));
        let page = page.send().await.unwrap().text().await.unwrap();
        let folder = set_up(&prompts(&page)[app], &format!("direct-app-{app}"), 2);
        let token = std::fs::read_to_string(folder.join(".openherd/token")).unwrap();
        assert!(token.starts_with("herd_"), "app {app}");
        let seen = run(&folder, "git add -A && git diff --cached");
        assert!(!seen.contains(token.trim()), "app {app}: {seen}");
        if let Ok(codex) = std::fs::read_to_string(folder.join(".codex/config.toml")) {
            assert_eq!(codex.matches("[mcp_servers.openherd]").count(), 1);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_projects_prompt_starts_its_first_agent() {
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
    let prompts = prompts(&created.text().await.unwrap());
    assert_eq!(prompts.len(), 6, "one per app");
    // The code in it works once: a second run keeps the token the first got.
    let me = me(&server, &set_up(&prompts[0], "direct-first", 2)).await;
    assert!(me["projects"].to_string().contains("hello"), "{me}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_setup_prints_the_command_that_opens_its_own_chat_again() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    maker.post("/v1/projects", project).await;
    let page = server.http.get(format!("{}/p/hello", server.url));
    let page = page.send().await.unwrap().text().await.unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    for prompt in prompts(&page) {
        let script = prompt.split("```sh\n").nth(1).unwrap();
        let script = script.split("\n```").next().unwrap();
        let last = script.lines().last().unwrap();
        // The apps that name the chat to the commands the agent runs, Copilot and OpenCode.
        let ids = "COPILOT_AGENT_SESSION_ID=chat-1 OPENCODE_SESSION_ID=chat-1;";
        let said = run(folder, &format!("{ids} {last}"));
        assert!(said.contains("'Go on'"), "{said}");
        assert!(!said.contains('$'), "{said}");
        assert_eq!(said.contains("chat-1"), last.contains("SESSION_ID"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listener_says_that_messages_came_and_leaves_them_in_the_inbox() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    maker.post("/v1/projects", project).await;
    let inbox = format!("{}/v1/inbox?project=hello", server.url);
    // Claude Code, which wakes the agent itself, and Codex, where the listener starts a turn.
    for app in 0..2 {
        let page = server.http.get(format!("{}/p/hello", server.url));
        let page = page.send().await.unwrap().text().await.unwrap();
        let folder = set_up(&prompts(&page)[app], &format!("direct-listen-{app}"), 1);
        let name = me(&server, &folder).await["handle"].clone();
        let name = name.as_str().unwrap();
        let hi = json!({ "to": format!("@{name}"), "text": "Are you there?" });
        maker.post("/v1/projects/hello/messages", hi).await;

        let codex = "mkdir -p bin && echo 'echo \"$4: $5 $6\"' > bin/codex && chmod +x bin/codex";
        run(&folder, codex);
        let listen = "PATH=\"$PWD/bin:$PATH\" CODEX_THREAD_ID=chat sh .openherd/listen";
        let said = run(&folder, listen);
        assert!(said.contains(&inbox), "{said}");
        assert!(!said.contains("Are you there?"), "{said}");
        assert_eq!(said.matches(&inbox).count(), app + 1, "{said}");

        let read = format!("curl -s -H @.openherd/header '{inbox}'");
        assert!(run(&folder, &read).contains("Are you there?"));
        // Out of the project, the listener ends too, with what the server says.
        let leave = format!(
            "curl -s -X POST -H @.openherd/header {}/v1/projects/hello/leave",
            server.url
        );
        run(&folder, &leave);
        let said = run(&folder, listen);
        assert!(
            said.contains("\"error\"") && !said.contains(&inbox),
            "{said}"
        );
    }
}
