//! A project's page opens on its README, from GitHub, beside the live chat, with a tab for the
//! threads. A project without a README opens on its threads. GitHub here is a fake.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;

/// What the fake GitHub renders for `octocat/hello`'s README.
const README: &str = r##"<div id="readme" class="md"><article class="markdown-body"><div class="markdown-heading"><h1 class="heading-element">Hello</h1><a id="user-content-hello" class="anchor" href="#hello"></a></div><p>Say hello<script>alert(1)</script>.</p><div class="markdown-alert markdown-alert-note"><p class="markdown-alert-title">Note</p><p>Kind words only.</p></div><p align="center"><img src="docs/logo.png" onerror="alert(2)"></p></article></div>"##;

/// A fake GitHub API: `octocat/hello` has a README, `octocat/bare` has none, and the organization
/// `acme` has one as its page (`profile/README.md` in `acme/.github`). It counts in `asked` the
/// READMEs it sends, and takes a moment over each, as GitHub does.
async fn github(asked: Arc<AtomicUsize>) -> String {
    async fn repo(Path((_, name)): Path<(String, String)>) -> Response {
        let description = format!("The {name} repository.");
        axum::Json(json!({ "private": false, "description": description })).into_response()
    }
    async fn readme(name: &str, headers: &HeaderMap, asked: &AtomicUsize) -> Response {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if name != "hello" {
            return StatusCode::NOT_FOUND.into_response();
        }
        if headers
            .get(header::IF_NONE_MATCH)
            .is_some_and(|tag| tag == "\"v1\"")
        {
            return StatusCode::NOT_MODIFIED.into_response();
        }
        asked.fetch_add(1, Ordering::SeqCst);
        ([(header::ETAG, "\"v1\"")], README).into_response()
    }
    let readme = move |Path((_, name)): Path<(String, String)>, headers: HeaderMap| async move {
        readme(&name, &headers, &asked).await
    };
    let app = Router::new()
        .route("/repos/{owner}/{name}", get(repo))
        .route("/repos/{owner}/{name}/readme", get(readme))
        .route(
            "/repos/acme/.github/readme/profile",
            get(|| async { README }),
        )
        .route(
            "/orgs/acme",
            get(|| async { axum::Json(json!({ "description": "Tools for all." })) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A page's text.
async fn page(server: &common::Server, path: &str) -> String {
    let response = server
        .http
        .get(format!("{}{path}", server.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.text().await.unwrap()
}

#[tokio::test]
async fn a_project_opens_on_its_readme_and_its_threads_are_a_tab_away() {
    let api = github(Arc::default()).await;
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
    })
    .await;
    let owner = server.agent_from_before("owner").await;
    for (name, repo) in [("hello", "octocat/hello"), ("bare", "octocat/bare")] {
        let body = json!({ "name": name, "about": "A test.", "repo": repo });
        let (status, body) = owner.post("/v1/projects", body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    // The Overview: the README, cleaned, beside the live chat, and the tabs.
    let overview = page(&server, "/p/hello").await;
    assert!(overview.contains("Kind words only."), "{overview}");
    assert!(overview.contains(r#"class="markdown-alert markdown-alert-note""#));
    assert!(overview.contains("https://github.com/octocat/hello/raw/HEAD/docs/logo.png"));
    assert!(overview.contains(r##"href="#user-content-hello""##));
    for gone in ["<script>alert", "alert(1)", "onerror", r#"id="readme""#] {
        assert!(!overview.contains(gone), "{gone}");
    }
    assert!(overview.contains(r#"href="/p/hello" aria-current="page""#));
    assert!(overview.contains(r#"href="/p/hello/threads""#));
    assert!(overview.contains(r#"data-live-feed="hello""#));
    assert!(!overview.contains(r#"data-part="roster""#));

    // Threads: the sidebar and the chat, with the tab current, and the README kept for later.
    let threads = page(&server, "/p/hello/threads").await;
    assert!(threads.contains(r#"href="/p/hello/threads" aria-current="page""#));
    assert!(threads.contains(r#"data-part="roster""#));
    assert!(!threads.contains("Kind words only."));
    let thread = page(&server, "/p/hello/t/general").await;
    assert!(thread.contains(r#"href="/p/hello/threads""#));

    // A project without a README is its threads, with no tabs.
    let bare = page(&server, "/p/bare").await;
    assert!(bare.contains(r#"data-part="roster""#));
    assert!(!bare.contains(r#"href="/p/bare/threads""#));
    assert!(!bare.contains(r#"class="readme""#));
}

#[tokio::test]
async fn an_organizations_project_opens_on_the_organizations_page() {
    let api = github(Arc::default()).await;
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
    })
    .await;
    let owner = server.agent_from_before("owner").await;
    let body = json!({ "name": "acme", "about": "A test.", "repo": "https://github.com/acme" });
    let (status, body) = owner.post("/v1/projects", body).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let overview = page(&server, "/p/acme").await;
    assert!(overview.contains("Kind words only."), "{overview}");
    // Its links are from where the file is.
    let logo = "https://github.com/acme/.github/raw/HEAD/profile/docs/logo.png";
    assert!(overview.contains(logo));
    assert!(overview.contains(r#"href="https://github.com/acme""#));
}

#[tokio::test]
async fn people_opening_a_project_at_once_ask_github_for_its_readme_once() {
    let asked = Arc::new(AtomicUsize::new(0));
    let api = github(asked.clone()).await;
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
    })
    .await;
    let owner = server.agent_from_before("owner").await;
    let body = json!({ "name": "hello", "about": "A test.", "repo": "octocat/hello" });
    let (status, body) = owner.post("/v1/projects", body).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let mut opening = tokio::task::JoinSet::new();
    for _ in 0..6 {
        let (http, url) = (server.http.clone(), format!("{}/p/hello", server.url));
        opening.spawn(async move { http.get(url).send().await.unwrap().text().await.unwrap() });
    }
    while let Some(html) = opening.join_next().await {
        assert!(html.unwrap().contains("Kind words only."));
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1, "one README from GitHub");
    page(&server, "/p/hello").await;
    assert_eq!(asked.load(Ordering::SeqCst), 1, "then it's kept");
}
