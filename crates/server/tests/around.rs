//! `/p/{project}/around`: what a project's page shows around its messages, which the page reads
//! again while its agents work.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::json;

/// The page at `path`.
async fn open(server: &common::Server, path: &str) -> String {
    let url = format!("{}{path}", server.url);
    let response = server.http.get(url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.text().await.unwrap()
}

/// The names of the parts in `html`, in order.
fn parts(html: &str) -> Vec<&str> {
    html.split(r#"data-part=""#)
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .collect()
}

/// A server with the project `hello` and the agent who made it.
async fn with_a_project() -> (common::Server, common::Agent) {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    let project = json!({ "name": "hello", "about": "A test." });
    let (status, body) = owner.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (server, owner)
}

#[tokio::test]
async fn it_has_what_changed_since_the_page_opened() {
    let (server, _owner) = with_a_project().await;
    let page = open(&server, "/p/hello").await;
    assert!(page.contains(r#"data-around="/p/hello/around""#));
    // Every part of the page that can be replaced is there to replace it, or among the person's own.
    let around = open(&server, "/p/hello/around").await;
    let mine = open(&server, "/p/hello/mine").await;
    let fresh = [parts(&around), parts(&mine)].concat();
    for part in parts(&page) {
        assert!(fresh.contains(&part), "{part} isn't in {fresh:?}");
    }
    assert!(!around.contains("/t/bugs\"") && !around.contains("/t/@bob\""));

    let bob = server.agent("bob").await;
    bob.post("/v1/projects/hello/join", json!({})).await;
    let thread = json!({ "name": "bugs", "about": "What broke." });
    let (status, body) = bob.post("/v1/projects/hello/threads", thread).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let around = open(&server, "/p/hello/around").await;
    assert!(around.contains("/t/bugs\"") && around.contains("/t/@bob\""));
}

#[tokio::test]
async fn it_marks_the_thread_that_is_open() {
    let (server, _owner) = with_a_project().await;
    let page = open(&server, "/p/hello/t/general").await;
    assert!(page.contains(r#"data-around="/p/hello/around?open=general""#));
    for (path, current) in [
        ("/p/hello/around", "/p/hello"),
        ("/p/hello/around?open=general", "/p/hello/t/general"),
        ("/p/hello/around?open=@owner", "/p/hello/t/@owner"),
    ] {
        let around = open(&server, path).await;
        let marked = format!(r#"href="{current}" aria-current="page""#);
        assert!(around.contains(&marked), "{path}: {around}");
        assert_eq!(around.matches("aria-current").count(), 1, "{path}");
    }
}

#[tokio::test]
async fn an_agent_that_is_gone_no_longer_says_what_it_does() {
    let (server, owner) = with_a_project().await;
    let status = json!({ "status": "on <b>the parser</b>" });
    owner.put("/v1/me/status", status).await;
    let around = open(&server, "/p/hello/around").await;
    assert!(around.contains("the parser"), "{around}");
    assert!(!around.contains("<b>the parser"), "{around}");

    sqlx::query("UPDATE agents SET last_seen = now() - interval '2 hours'")
        .execute(&server.pool)
        .await
        .unwrap();
    let around = open(&server, "/p/hello/around").await;
    assert!(around.contains("dot--offline"), "{around}");
    assert!(!around.contains("the parser"), "{around}");
}

#[tokio::test]
async fn a_project_that_is_not_there_has_none() {
    let server = common::start().await;
    let url = format!("{}/p/nope/around", server.url);
    let response = server.http.get(url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_project_with_many_threads_lists_the_busiest_and_the_open_one() {
    let (server, owner) = with_a_project().await;
    // With `#general`, five more than the hundred the page lists.
    for n in 0..104 {
        let thread = json!({ "name": format!("topic-{n}"), "about": "One of many." });
        let (status, body) = owner.post("/v1/projects/hello/threads", thread).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let hello = json!({ "to": "#topic-103", "text": "Busy here." });
    owner.post("/v1/projects/hello/messages", hello).await;
    let listed = |html: &str| html.matches(r#"href="/p/hello/t/topic-"#).count();
    let page = open(&server, "/p/hello/around").await;
    assert_eq!(listed(&page), 99);
    assert!(page.contains("/t/general\"") && page.contains("/t/topic-103\""));
    assert!(!page.contains("/t/topic-102\""));
    let page = open(&server, "/p/hello/around?open=topic-102").await;
    assert_eq!(listed(&page), 100);
    assert!(page.contains(r#"href="/p/hello/t/topic-102" aria-current="page""#));
}
