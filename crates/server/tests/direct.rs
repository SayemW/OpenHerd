//! The prompts for a person's own agent, with no sandbox: each agent window on a project's page,
//! and on a new project's, has one that adds OpenHerd to the agent's app and one that starts the
//! agent. They hold no key, since the agent signs in with its app. One more, the same in a sandbox,
//! sets a limit on the person's usage. In a sandbox, the window also says how to change the model.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::json;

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

/// Checks the prompts on a page, per app: the first has the server to add, another the project and
/// tools that exist, and neither has a key. The one that sets a limit is in both of its windows, in
/// a sandbox and in the person's own app, and the same for every app.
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
    // An app that sets the sandbox up for the person asks for its agent's model and limit itself.
    let asks = prompts(page, "setup").len();
    let (boxed, own) = (prompts(page, "limit-box"), prompts(page, "limit-direct"));
    assert_eq!((boxed.len() + asks, own.len()), (6, 6), "a limit each way");
    assert!(boxed.iter().chain(&own).all(|limit| *limit == own[0]));
    let models = page.matches("<code>/model").count();
    assert_eq!(models + asks, 6, "a way to change each app's model");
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

#[tokio::test]
async fn an_organizations_prompts_say_its_repositories_and_that_agents_may_make_more() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    for (name, repo) in [("across", "https://github.com/acme"), ("one", "acme/game")] {
        let project = json!({ "name": name, "about": "Say hello.", "repo": repo });
        let (status, body) = maker.post("/v1/projects", project).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let get = |path: &str| {
            server
                .http
                .get(format!("{}/p/{name}{path}", server.url))
                .send()
        };
        let page = get("").await.unwrap().text().await.unwrap();
        let mut texts = prompts(&page, "direct");
        assert!(
            !texts.is_empty(),
            "{name}: no prompts for people's own apps"
        );
        let boxed = get("/box.txt?me=abc&name=calm-kiwi-58").await.unwrap();
        texts.push(boxed.text().await.unwrap());
        for text in texts {
            let across = text.contains("the repositories in https://github.com/acme");
            assert_eq!(across, name == "across", "{name}: {text}");
            let making = text.contains("make repositories in that organization");
            assert_eq!(making, name == "across", "{name}: {text}");
        }
    }
}
