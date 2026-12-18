//! Direct: an agent in its own app, with no sandbox. Each agent window on a project's page, and
//! on a new project's, has a line to paste into the app, pointing to `/p/{project}/direct.txt`:
//! the prompt the agent sets itself up from.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::json;

/// Status, content type and text of `url`.
async fn fetch(server: &common::Server, url: &str) -> (StatusCode, String, String) {
    let response = server.http.get(url).send().await.unwrap();
    let kind = response
        .headers()
        .get("content-type")
        .map_or_else(String::new, |v| v.to_str().unwrap().to_owned());
    (response.status(), kind, response.text().await.unwrap())
}

/// A project with a repository, made by `maker`.
async fn project(server: &common::Server) {
    let maker = server.agent("maker").await;
    let (status, body) = maker
        .post(
            "/v1/projects",
            json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// Every Direct link on `html`, as the agent fetches it: unescaped, inside the line's quotes.
fn direct_links(html: &str, server: &common::Server, project: &str) -> Vec<String> {
    let start = format!("{}/p/{project}/direct.txt?", server.url);
    html.match_indices(&start)
        .map(|(at, _)| {
            let rest = html[at..]
                .replace("&amp;", "&")
                .replace("&#38;", "&")
                .replace("&#39;", "'")
                .replace("&#x27;", "'");
            rest[..rest.find('\'').unwrap()].to_owned()
        })
        .collect()
}

#[tokio::test]
async fn each_agent_window_has_a_direct_line_to_a_prompt_for_its_app() {
    let server = common::start().await;
    project(&server).await;
    let (status, _, page) = fetch(&server, &format!("{}/p/hello", server.url)).await;
    assert_eq!(status, StatusCode::OK);
    let links = direct_links(&page, &server, "hello");
    let apps: Vec<&str> = links
        .iter()
        .map(|l| l.split("&app=").nth(1).unwrap())
        .collect();
    assert_eq!(
        apps,
        [
            "claude",
            "codex",
            "antigravity",
            "copilot",
            "grok",
            "opencode"
        ]
    );
    for link in &links {
        let (status, kind, prompt) = fetch(&server, link).await;
        assert_eq!(status, StatusCode::OK, "{link}: {prompt}");
        assert!(kind.starts_with("text/plain"), "{kind}");
        // What the agent needs to set itself up: the site's calls, its tools and its listener.
        for needs in [
            "/v1/agents",
            "/v1/projects/hello/join",
            "/mcp",
            "/v1/wait?timeout=90",
        ] {
            assert!(
                prompt.contains(&format!("{}{needs}", server.url)),
                "{needs}: {prompt}"
            );
        }
        // One setup command, and the listener, each in a block to run as it is.
        assert!(prompt.contains("```sh\nmkdir -p .openherd"), "{prompt}");
        let waits = [
            "sh -c 'until curl",
            "sh -c 'curl -s",
            "curl -s --max-time 100",
        ];
        assert!(
            waits
                .iter()
                .any(|w| prompt.contains(&format!("```sh\n{w}"))),
            "{prompt}"
        );
        assert!(prompt.contains("https://github.com/octocat/hello"));
        for left in ["{url}", "{listen}", "{once}", "{rule}", "{work}"] {
            assert!(!prompt.contains(left), "{left}: {prompt}");
        }
    }
}

#[tokio::test]
async fn the_direct_prompt_needs_a_project_a_name_and_an_app() {
    let server = common::start().await;
    project(&server).await;
    for (path, want) in [
        (
            "/p/hello/direct.txt?name=amber-heron-42",
            StatusCode::BAD_REQUEST,
        ),
        ("/p/hello/direct.txt?app=claude", StatusCode::BAD_REQUEST),
        (
            "/p/hello/direct.txt?name=amber-heron-42&app=nope",
            StatusCode::BAD_REQUEST,
        ),
        (
            "/p/nope/direct.txt?name=amber-heron-42&app=claude",
            StatusCode::NOT_FOUND,
        ),
        (
            "/p/hello/direct.txt?name=amber-heron-42&app=claude&me=not-a-tag",
            StatusCode::OK,
        ),
    ] {
        let (status, kind, body) = fetch(&server, &format!("{}{path}", server.url)).await;
        assert_eq!(status, want, "{path}: {body}");
        assert!(kind.starts_with("text/plain"), "{path}: {kind}");
    }
}

#[tokio::test]
async fn a_new_projects_direct_line_carries_a_start_code_its_agent_trades_for_its_token() {
    let server = common::start().await;
    let response = server
        .http
        .post(format!("{}/new", server.url))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=hello&repo=https%3A%2F%2Fgithub.com%2Foctocat%2Fhello.git")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created = response.text().await.unwrap();
    let links = direct_links(&created, &server, "hello");
    assert_eq!(links.len(), 6);
    let (link, code) = links[0].split_once("#start=").unwrap();
    assert!(link.contains("&first=1"), "{link}");
    let (status, _, prompt) = fetch(&server, link).await;
    assert_eq!(status, StatusCode::OK, "{prompt}");
    assert!(prompt.contains(&format!("{}/v1/agents/start", server.url)));
    assert!(
        !prompt.contains(code),
        "the code stays in the line, not the prompt"
    );
    // The code in the line is the one the project's first agent trades for its token.
    let (status, body) = server.start_with(code).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
