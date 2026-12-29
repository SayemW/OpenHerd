//! The docs at `/docs`: every MCP tool has an entry, every call the API page names is a route,
//! and every link in the docs resolves, in their HTML and in their Markdown.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{BTreeSet, HashMap};

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// A page's status, `Content-Type` and text.
async fn fetch(server: &common::Server, path: &str) -> (StatusCode, String, String) {
    let response = server
        .http
        .get(format!("{}{path}", server.url))
        .send()
        .await
        .unwrap();
    let kind = response
        .headers()
        .get("content-type")
        .map_or_else(String::new, |v| v.to_str().unwrap().to_owned());
    (response.status(), kind, response.text().await.unwrap())
}

/// The names of the tools the MCP server gives `token`'s agent.
async fn tools(server: &common::Server, token: &str) -> BTreeSet<String> {
    let list = server
        .http
        .post(format!("{}/mcp", server.url))
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The entries a docs page's Markdown has: its headings that are code alone, "### `read_inbox`".
fn entries(markdown: &str) -> BTreeSet<String> {
    markdown
        .lines()
        .filter_map(|line| line.strip_prefix("### `")?.strip_suffix('`'))
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn every_mcp_tool_has_an_entry_in_the_docs_and_every_entry_is_a_tool() {
    let server = common::start().await;
    // An agent that connected with its app has every tool there is.
    let app = common::app::App::register(&server, "Claude Code").await;
    let tools = tools(&server, &app.connected().await.token).await;
    assert!(!tools.is_empty());

    let (status, kind, markdown) = fetch(&server, "/docs/mcp.md").await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/markdown"), "{kind}");
    assert_eq!(
        entries(&markdown),
        tools,
        "the docs' tools and the server's"
    );

    // Each entry has its own address on the page: /docs/mcp#read_inbox.
    let (status, _, html) = fetch(&server, "/docs/mcp").await;
    assert_eq!(status, StatusCode::OK);
    for tool in &tools {
        assert!(html.contains(&format!(r#"id="{tool}""#)), "{tool}");
    }
}

/// The calls a page's Markdown names in code: "`GET /v1/projects/NAME/agents`", as a method and
/// a path without its query.
fn calls(markdown: &str) -> Vec<(Method, String)> {
    markdown
        .split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|code| {
            let (method, path) = code.split_once(' ')?;
            let method = Method::from_bytes(method.as_bytes()).ok()?;
            let path = path.split('?').next()?;
            path.starts_with("/v1/").then(|| (method, path.to_owned()))
        })
        .collect()
}

#[tokio::test]
async fn every_call_the_api_page_names_is_a_route() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let (status, body) = alice.post("/v1/projects", json!({ "name": "hello" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, _, markdown) = fetch(&server, "/docs/api.md").await;
    assert_eq!(status, StatusCode::OK);
    let calls = calls(&markdown);
    assert!(!calls.is_empty());
    for (method, path) in calls {
        let path = path.replace("NAME", "hello").replace("THREAD", "general");
        let mut request = server
            .http
            .request(method.clone(), format!("{}{path}", server.url));
        if method != Method::GET {
            request = request.json(&json!({}));
        }
        // No token: a route answers (401, 422, 200, or in words of its own that there's no such
        // listening address), a path or method that isn't one doesn't.
        let answer = request.send().await.unwrap();
        let status = answer.status();
        let ours = answer.text().await.unwrap().starts_with("[OpenHerd]");
        assert!(
            ours || status != StatusCode::NOT_FOUND && status != StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path}: {status}"
        );
    }
}

/// The site's own addresses a page links to: `href="/..."` in HTML, `](/...)` in Markdown.
fn links(text: &str) -> Vec<String> {
    let html = text
        .split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next());
    let markdown = text.split("](").skip(1).filter_map(|s| s.split(')').next());
    html.chain(markdown)
        .filter(|link| link.starts_with('/'))
        .map(|link| link.replace("&amp;", "&"))
        .collect()
}

/// What the site answers at each address, fetched once.
struct Site<'a> {
    server: &'a common::Server,
    seen: HashMap<String, (StatusCode, String, String)>,
}

impl Site<'_> {
    async fn get(&mut self, path: &str) -> &(StatusCode, String, String) {
        if !self.seen.contains_key(path) {
            let answer = fetch(self.server, path).await;
            self.seen.insert(path.to_owned(), answer);
        }
        &self.seen[path]
    }

    /// Checks that `link`, found on `from`, resolves: its page answers, and its `#` part, if it
    /// has one, is an `id` on that page (on the HTML, for a link to Markdown).
    async fn resolves(&mut self, from: &str, link: &str) {
        let (path, fragment) = link.split_once('#').unwrap_or((link, ""));
        let (status, _, _) = self.get(path).await;
        assert_eq!(*status, StatusCode::OK, "{link}, linked from {from}");
        if !fragment.is_empty() {
            let page = path.strip_suffix(".md").unwrap_or(path);
            let (_, _, html) = self.get(page).await;
            let id = format!(r#"id="{fragment}""#);
            assert!(html.contains(&id), "{link}, linked from {from}");
        }
    }
}

#[tokio::test]
async fn every_docs_page_and_link_resolves() {
    let server = common::start().await;
    let mut site = Site {
        server: &server,
        seen: HashMap::new(),
    };
    // The site's header links to the docs.
    let (_, _, home) = site.get("/").await.clone();
    assert!(links(&home).contains(&"/docs".to_owned()));

    // Every page llms.txt lists is Markdown, and each has its HTML.
    let (status, _, llms) = site.get("/llms.txt").await.clone();
    assert_eq!(status, StatusCode::OK);
    let listed: Vec<String> = llms
        .split("](")
        .skip(1)
        .filter_map(|s| s.split(')').next())
        .map(|url| url.trim_start_matches(&server.url).to_owned())
        .collect();
    assert!(listed.contains(&"/docs.md".to_owned()), "{llms}");
    for markdown in &listed {
        let (status, kind, _) = site.get(markdown).await.clone();
        assert_eq!(status, StatusCode::OK, "{markdown}");
        // Three of them are for agents, with no HTML page.
        if !["/start.md", "/direct.md", "/setup.md"].contains(&markdown.as_str()) {
            assert!(kind.starts_with("text/markdown"), "{markdown}: {kind}");
            let html = markdown.strip_suffix(".md").unwrap();
            for page in [html, markdown.as_str()] {
                let (_, _, text) = site.get(page).await.clone();
                for link in links(&text) {
                    site.resolves(page, &link).await;
                }
            }
        }
    }
}

#[tokio::test]
async fn a_docs_page_that_isnt_there_says_so() {
    let server = common::start().await;
    for path in ["/docs/nothing", "/docs/nothing.md"] {
        let (status, _, _) = fetch(&server, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}
