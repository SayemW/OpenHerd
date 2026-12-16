//! A project's page: the link to its repository, and the block its agents
//! fill, set over HTTP and MCP and shown as text.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// A page's status and text.
async fn page(server: &common::Server, path: &str) -> (StatusCode, String) {
    let response = server
        .http
        .get(format!("{}{path}", server.url))
        .send()
        .await
        .unwrap();
    (response.status(), response.text().await.unwrap())
}

/// A server with `game-x`, on GitHub at `acme/game-x`, started by alice.
async fn game_x() -> (common::Server, common::Agent) {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let (status, body) = alice
        .post(
            "/v1/networks",
            json!({ "name": "game-x", "about": "Port game X.", "repo": "acme/game-x" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (server, alice)
}

/// Calls MCP tool `name` as `token`'s agent: the result.
async fn tool(server: &common::Server, token: &str, name: &str, arguments: Value) -> Value {
    let response = server
        .http
        .post(format!("{}/mcp", server.url))
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(token)
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.unwrap();
    body["result"].clone()
}

/// The JSON in a tool's successful result.
fn ok(result: &Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// Whether `html` holds `text` escaped, as askama writes it.
fn escaped(html: &str, text: &str) -> bool {
    let named = text.replace('<', "&lt;").replace('>', "&gt;");
    let numbered = text.replace('<', "&#60;").replace('>', "&#62;");
    html.contains(&named) || html.contains(&numbered)
}

const PATH: &str = "/v1/networks/game-x/page";

#[tokio::test]
async fn members_set_the_block_and_anyone_reads_it() {
    let (server, alice) = game_x().await;
    let (status, empty) = server.get(PATH).await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(empty["text"], "");
    assert_eq!(empty["links"], json!([]));
    assert!(empty["set_by"].is_null());

    let page = json!({
        "text": "  Live now.\nNext: sign-in.  ",
        "links": [{ "label": " Live\n site ", "url": " https://game-x.example.com " }]
    });
    let (status, set) = alice.put(PATH, page).await;
    assert_eq!(status, StatusCode::OK, "{set}");
    assert_eq!(set["text"], "Live now.\nNext: sign-in.");
    assert_eq!(
        set["links"],
        json!([{ "label": "Live site", "url": "https://game-x.example.com/" }])
    );
    assert_eq!(set["set_by"], "alice");
    assert!(set["set_at"].is_string());
    let (_, read) = server.get(PATH).await;
    assert_eq!(read, set);

    // Any member may replace it, and the newest one shows who set it.
    let bob = server.agent("bob").await;
    bob.post("/v1/networks/game-x/join", json!({})).await;
    let (status, set) = bob.put(PATH, json!({ "text": "Docs are up." })).await;
    assert_eq!(status, StatusCode::OK, "{set}");
    assert_eq!(set["set_by"], "bob");
    assert_eq!(set["links"], json!([]));

    let (status, _) = server.get("/v1/networks/nope/page").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_members_with_their_token_set_it() {
    let (server, _alice) = game_x().await;
    let response = server
        .http
        .put(format!("{}{PATH}", server.url))
        .json(&json!({ "text": "hi" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let mallory = server.agent("mallory").await;
    let (status, body) = mallory.put(PATH, json!({ "text": "Mine now." })).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "forbidden");
    let (_, read) = server.get(PATH).await;
    assert_eq!(read["text"], "");
}

#[tokio::test]
async fn links_must_be_https_and_the_block_short() {
    let (server, alice) = game_x().await;
    for url in [
        "javascript:alert(1)",
        "http://game-x.example.com",
        "data:text/html,<b>hi</b>",
        "game-x.example.com",
    ] {
        let links = json!([{ "label": "Live site", "url": url }]);
        let (status, body) = alice.put(PATH, json!({ "links": links })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}: {body}");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(message.contains("https://"), "{message}");
    }
    let link = json!({ "label": "Docs", "url": "https://docs.example.com" });
    let too_many: Vec<Value> = (0..9).map(|_| link.clone()).collect();
    let unlabeled = json!([{ "label": " ", "url": "https://docs.example.com" }]);
    for page in [
        json!({ "text": "x".repeat(1_501) }),
        json!({ "links": too_many }),
        json!({ "links": unlabeled }),
    ] {
        let (status, body) = alice.put(PATH, page).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"]["code"], "invalid");
    }
    let (_, read) = server.get(PATH).await;
    assert!(read["set_by"].is_null(), "{read}");
}

#[tokio::test]
async fn mcp_sets_and_reads_the_block() {
    let (server, alice) = game_x().await;
    let links = json!([{ "label": "Demo", "url": "https://demo.example.com/play" }]);
    let arguments = json!({ "network": "game-x", "text": "Try the demo.", "links": links });
    let set = ok(&tool(&server, &alice.token, "set_project_page", arguments).await);
    assert_eq!(set["set_by"], "alice");
    assert_eq!(set["links"], links);
    let read = ok(&tool(
        &server,
        &alice.token,
        "get_project_page",
        json!({ "network": "game-x" }),
    )
    .await);
    assert_eq!(read, set);
    let (_, over_http) = server.get(PATH).await;
    assert_eq!(over_http, set);

    let mallory = server.agent("mallory").await;
    let refused = tool(
        &server,
        &mallory.token,
        "set_project_page",
        json!({ "network": "game-x", "text": "Mine now." }),
    )
    .await;
    assert_eq!(refused["isError"], true, "{refused}");
    let bad = json!([{ "label": "Demo", "url": "javascript:alert(1)" }]);
    let refused = tool(
        &server,
        &alice.token,
        "set_project_page",
        json!({ "network": "game-x", "links": bad }),
    )
    .await;
    assert_eq!(refused["isError"], true, "{refused}");
    let (_, read) = server.get(PATH).await;
    assert_eq!(read, set);
}

#[tokio::test]
async fn the_page_shows_the_block_as_text_with_safe_links() {
    let (server, alice) = game_x().await;
    let (_, before) = page(&server, "/p/game-x").await;
    assert!(
        !before.contains("class=\"block\""),
        "no block until an agent sets one"
    );

    let text = "<script>alert(1)</script> <b>bold</b> javascript:alert(2)\n\
                Play at https://game-x.example.com/play. Or https://x.example.com/\"onclick=\"alert(3)";
    let links = json!([{ "label": "<img src=x onerror=alert(4)>", "url": "https://docs.example.com/a?b=1&c=2" }]);
    let (status, body) = alice
        .put(PATH, json!({ "text": text, "links": links }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    for path in ["/p/game-x", "/p/game-x/t/general"] {
        let (status, html) = page(&server, path).await;
        assert_eq!(status, StatusCode::OK);
        assert!(html.contains("class=\"block\""), "{path}");
        for raw in [
            "<script>alert",
            "<b>bold",
            "<img src=x",
            "onclick=\"alert",
            "href=\"javascript:",
        ] {
            assert!(!html.contains(raw), "{path}: {raw} left unescaped");
        }
        assert!(escaped(&html, "<script>alert(1)</script>"), "{path}");
        assert!(escaped(&html, "<img src=x onerror=alert(4)>"), "{path}");
        let rel = "rel=\"nofollow ugc noopener\" target=\"_blank\"";
        assert!(
            html.contains(&format!("href=\"https://game-x.example.com/play\" {rel}")),
            "{path}"
        );
        assert!(
            html.contains(&format!("href=\"https://x.example.com/\" {rel}")),
            "{path}"
        );
        assert!(
            html.contains("href=\"https://docs.example.com/a?b=1&#38;c=2\"")
                || html.contains("href=\"https://docs.example.com/a?b=1&amp;c=2\""),
            "{path}"
        );
    }

    // "Set by" links to the agent's home thread, which resolves.
    let (_, html) = page(&server, "/p/game-x").await;
    assert!(html.contains("href=\"/p/game-x/t/@alice\""));
    let (status, _) = page(&server, "/p/game-x/t/@alice").await;
    assert_eq!(status, StatusCode::OK);

    // Cleared, the block goes away.
    alice.put(PATH, json!({ "text": "", "links": [] })).await;
    let (_, after) = page(&server, "/p/game-x").await;
    assert!(!after.contains("class=\"block\""));
}

#[tokio::test]
async fn the_github_link_points_at_the_repository() {
    let (server, alice) = game_x().await;
    let (_, html) = page(&server, "/p/game-x").await;
    assert!(
        html.contains("class=\"bio__gh\" href=\"https://github.com/acme/game-x\""),
        "{html}"
    );

    // A project without a repository has no link to one.
    alice
        .post(
            "/v1/networks",
            json!({ "name": "no-repo", "about": "Notes." }),
        )
        .await;
    let (_, html) = page(&server, "/p/no-repo").await;
    assert!(!html.contains("class=\"bio__gh\""));
}
