//! A new project's repository must be public on GitHub, and GitHub must say so: when GitHub is
//! rate limited, down or not answering, the form refuses and says to try again. GitHub here is
//! a fake.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;

/// The site's GitHub token in these tests.
const TOKEN: &str = "test-token";

/// A fake GitHub API that answers only with our token. `octocat/open` is public and
/// `octocat/secret` private (the token may see it); for `limited`, `busy` and `broken` GitHub
/// is rate limited (403, then 429) or failing (500); nothing else is there.
async fn github() -> String {
    async fn repo(Path((_, name)): Path<(String, String)>, headers: HeaderMap) -> Response {
        let ours = format!("Bearer {TOKEN}");
        if headers
            .get(header::AUTHORIZATION)
            .is_none_or(|v| v != &ours)
        {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let found =
            |private: bool| axum::Json(json!({ "private": private, "description": "A test." }));
        match name.as_str() {
            "open" => found(false).into_response(),
            "secret" => found(true).into_response(),
            "limited" => (StatusCode::FORBIDDEN, [("x-ratelimit-remaining", "0")]).into_response(),
            "busy" => StatusCode::TOO_MANY_REQUESTS.into_response(),
            "broken" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
    let app = Router::new().route("/repos/{owner}/{name}", get(repo));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

#[tokio::test]
async fn a_repository_gets_in_only_when_github_says_it_is_public() {
    let api = github().await;
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
        config.github_token = Some(TOKEN.to_owned());
    })
    .await;

    // Rate limited, failing, private or missing: the form refuses, and there's no project.
    for repo in ["limited", "busy", "broken", "secret", "missing"] {
        let name = format!("repo-{repo}");
        let status = server
            .new_project(&name, &format!("octocat/{repo}"), &[])
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{repo}");
        assert!(!server.has_project(&name).await, "{repo}");
    }

    // Public, asked with the site's token: the project starts.
    let status = server.new_project("repo-open", "octocat/open", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(server.has_project("repo-open").await);
}

#[tokio::test]
async fn no_project_starts_when_github_does_not_answer() {
    // Nothing listens on port 1.
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = "http://127.0.0.1:1".to_owned();
    })
    .await;
    let status = server.new_project("hello", "octocat/hello", &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!server.has_project("hello").await);
}
