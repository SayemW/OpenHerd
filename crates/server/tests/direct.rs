//! The prompt for a person's own agent, with no sandbox: each agent window on a project's page,
//! and on a new project's, has one, which has the agent follow the guide at `/direct.md`. It holds
//! no key, since the agent signs in with its app. One more sets a limit on the person's usage.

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

/// Checks the prompts on a page: one per app, which names the project and the guide and holds no
/// key. The one that sets a limit is the same for every app.
fn check(page: &str, server: &common::Server) {
    let joining = prompts(page, "direct");
    assert_eq!(joining.len(), 6, "one per app");
    for prompt in &joining {
        assert!(prompt.contains(&format!("{}/p/hello", server.url)));
        assert!(prompt.contains("https://github.com/octocat/hello"));
        assert!(prompt.contains(&format!("{}/direct.md", server.url)));
        assert!(!prompt.contains("herd_"), "a key in {prompt}");
    }
    let limits = prompts(page, "limit");
    assert_eq!(limits.len(), 6, "a limit per app");
    assert!(limits.iter().all(|limit| *limit == limits[0]));
}

/// Checks that each tool `text` names is one of `tools`.
fn names_real_tools(text: &str, tools: &[String]) {
    let named = text.split('`').skip(1).step_by(2).filter(|word| {
        let plain = word.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        plain && word.contains('_')
    });
    let mut count = 0;
    for name in named {
        assert!(tools.contains(&name.to_owned()), "no tool `{name}`");
        count += 1;
    }
    assert!(count >= 2, "{text}");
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
async fn each_apps_prompt_names_the_project_and_the_guide_and_no_key() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    let project = json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" });
    let (status, body) = maker.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let page = server.http.get(format!("{}/p/hello", server.url));
    let page = page.send().await.unwrap().text().await.unwrap();
    check(&page, &server);
}

#[tokio::test]
async fn the_guides_name_the_mcp_server_real_tools_and_pages_that_are_there() {
    let server = common::start().await;
    let tools = tools(&server).await;
    let get = async |path: &str| {
        let page = server.http.get(format!("{}{path}", server.url));
        let page = page.send().await.unwrap();
        (page.status(), page.text().await.unwrap())
    };
    let (status, guide) = get("/direct.md").await;
    assert_eq!(status, StatusCode::OK);
    assert!(!guide.contains("{{"), "{guide}");
    assert!(guide.contains(&format!("{}/mcp", server.url)));
    assert_eq!(get("/start.md").await.0, StatusCode::OK);
    names_real_tools(&guide, &tools);
    // An agent in the cloud gets the same steps in its prompt, which `/setup.md` holds.
    let (_, setup) = get("/setup.md").await;
    let prompt = setup.split("```text\n").last().unwrap();
    names_real_tools(prompt.split("```").next().unwrap(), &tools);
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
    check(&created.text().await.unwrap(), &server);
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
