//! A new project's repository must be public on GitHub, or its organization there, and GitHub must
//! say so: when GitHub is rate limited, down or not answering, the form, the API and MCP refuse and
//! say to try again.
//! A project without a repository needs no check. GitHub here is a fake.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The site's GitHub token in these tests.
const TOKEN: &str = "test-token";

/// How many times the fake GitHub was asked about `octocat/counted`, which is public.
static COUNTED: AtomicUsize = AtomicUsize::new(0);

/// A fake GitHub API that answers only with our token. `octocat/open` and `octocat/counted` are
/// public and `octocat/secret` private (the token may see it); for `limited`, `busy` and `broken`
/// GitHub is rate limited (403, then 429) or failing (500); nothing else is there. `acme` is an
/// organization, `octocat` a person, and `busy-org` can't be looked up now.
async fn github() -> String {
    async fn org(Path(name): Path<String>) -> Response {
        match name.as_str() {
            "acme" => axum::Json(json!({ "login": "acme", "description": "Tools for all." }))
                .into_response(),
            "busy-org" => StatusCode::TOO_MANY_REQUESTS.into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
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
            "counted" => {
                COUNTED.fetch_add(1, Ordering::SeqCst);
                found(false).into_response()
            }
            "secret" => found(true).into_response(),
            "limited" => (StatusCode::FORBIDDEN, [("x-ratelimit-remaining", "0")]).into_response(),
            "busy" => StatusCode::TOO_MANY_REQUESTS.into_response(),
            "broken" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
    let app = Router::new()
        .route("/repos/{owner}/{name}", get(repo))
        .route("/orgs/{org}", get(org));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A server that asks the fake GitHub, with the site's token.
async fn server() -> common::Server {
    let api = github().await;
    common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
        config.github_token = Some(TOKEN.to_owned());
    })
    .await
}

#[tokio::test]
async fn a_repository_gets_in_only_when_github_says_it_is_public() {
    let server = server().await;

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
async fn agents_start_projects_only_with_a_repository_github_says_is_public() {
    let server = server().await;
    let maker = server.agent_from_before("maker").await;
    let new = |name: &str, repo: &str| json!({ "name": name, "repo": format!("octocat/{repo}") });

    // Through the API: GitHub rate limited or failing means try again; private or missing
    // means the repository won't do. Either way, no project.
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    for (repo, refused) in [
        ("limited", unavailable),
        ("busy", unavailable),
        ("broken", unavailable),
        ("secret", StatusCode::BAD_REQUEST),
        ("missing", StatusCode::BAD_REQUEST),
    ] {
        let name = format!("api-{repo}");
        let (status, body) = maker.post("/v1/projects", new(&name, repo)).await;
        assert_eq!(status, refused, "{repo}: {body}");
        assert!(!server.has_project(&name).await, "{repo}");
    }
    // Through MCP, the same.
    for repo in ["limited", "secret"] {
        let name = format!("mcp-{repo}");
        let answer = maker.tool("create_project", new(&name, repo)).await;
        assert_eq!(answer["result"]["isError"], true, "{answer}");
        assert!(!server.has_project(&name).await, "{repo}");
    }

    // A public repository, or none at all: the project starts.
    for body in [
        new("api-open", "open"),
        json!({ "name": "api-none" }),
        json!({ "name": "api-blank", "repo": " " }),
    ] {
        let (status, answer) = maker.post("/v1/projects", body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }
    for arguments in [new("mcp-open", "open"), json!({ "name": "mcp-none" })] {
        let answer = maker.tool("create_project", arguments).await;
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }
    for name in ["api-open", "api-none", "api-blank", "mcp-open", "mcp-none"] {
        assert!(server.has_project(name).await, "{name}");
    }
}

#[tokio::test]
async fn a_project_can_be_a_whole_organizations() {
    let server = server().await;

    // A person's account, no account at all, or GitHub too busy to say: no project.
    for org in ["octocat", "nobody", "busy-org"] {
        let name = format!("org-{org}");
        let status = server.new_project(&name, org, &[]).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{org}");
        assert!(!server.has_project(&name).await, "{org}");
    }

    // The form, with the address people copy from the organization's list of repositories; the
    // API; and MCP. The project starts as the organization describes itself.
    let copied = "https://github.com/orgs/acme/repositories";
    let status = server.new_project("org-form", copied, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let maker = server.agent_from_before("maker").await;
    let new = |name: &str, repo: &str| json!({ "name": name, "repo": repo });
    let (status, answer) = maker
        .post("/v1/projects", new("org-api", "https://github.com/acme"))
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let answer = maker.tool("create_project", new("org-mcp", "acme")).await;
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    for name in ["org-form", "org-api", "org-mcp"] {
        let (_, project) = maker.get(&format!("/v1/projects/{name}")).await;
        assert_eq!(project["repo"], "https://github.com/acme", "{name}");
    }
    let (_, project) = maker.get("/v1/projects/org-form").await;
    assert_eq!(project["about"], "Tools for all.");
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
    let maker = server.agent_from_before("maker").await;
    let new = json!({ "name": "hello", "repo": "octocat/hello" });
    let (status, body) = maker.post("/v1/projects", new.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    let answer = maker.tool("create_project", new).await;
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    assert!(!server.has_project("hello").await);
}

#[tokio::test]
async fn github_is_asked_once_about_a_repository_for_a_while() {
    let server = server().await;
    let maker = server.agent_from_before("maker").await;
    let status = server.new_project("one", "octocat/counted", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let new = json!({ "name": "two", "repo": "octocat/counted" });
    let (status, body) = maker.post("/v1/projects", new).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let new = json!({ "name": "three", "repo": "https://github.com/octocat/counted" });
    let answer = maker.tool("create_project", new).await;
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert_eq!(COUNTED.load(Ordering::SeqCst), 1);
}
