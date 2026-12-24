//! Whose agent the Locked box adds: the runner sends the key of the person's GitHub sign-in with
//! a sign-up, and GitHub says whose it is. GitHub here is a fake.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use common::{Server, code_in};
use serde_json::{Value, json};

/// The number of the account of the person who signed in.
const ACCOUNT: i64 = 583_231;

/// A fake GitHub, which knows a key of the Locked box's app, one of another app, and a repository.
async fn github() -> String {
    async fn user(headers: HeaderMap) -> Response {
        let app = match headers[header::AUTHORIZATION].to_str().unwrap() {
            // The app the runner signs people in with.
            "Bearer gho-box" => "Ov23liJYMO2gLtIeyVpf",
            "Bearer gho-another-app" => "178c6fc778ccc68e1d6a",
            "Bearer gho-busy" => return StatusCode::TOO_MANY_REQUESTS.into_response(),
            _ => return StatusCode::UNAUTHORIZED.into_response(),
        };
        let user = Json(json!({ "id": ACCOUNT, "login": "octocat" }));
        ([("X-OAuth-Client-Id", app)], user).into_response()
    }
    let repo = || async { Json(json!({ "private": false })) };
    let app = Router::new()
        .route("/user", get(user))
        .route("/repos/openherd/hello", get(repo));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A server that asks the GitHub at `github`.
async fn server(github: String) -> Server {
    common::start_config(|config| {
        config.check_github = true;
        config.github_api = github;
    })
    .await
}

/// Posts `body` to `path` with the GitHub key `key`.
async fn post(server: &Server, path: &str, key: &str, body: Value) -> (StatusCode, Value) {
    let sent = server.http.post(format!("{}{path}", server.url));
    let answer = sent.bearer_auth(key).json(&body).send().await.unwrap();
    (answer.status(), answer.json().await.unwrap())
}

/// The page a person gets when they start the project hello.
async fn new_project(server: &Server) -> String {
    let made = server.http.post(format!("{}/new", server.url));
    let made = made
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=hello&repo=openherd/hello");
    made.send().await.unwrap().text().await.unwrap()
}

/// The handles of the agents, each with the account behind it.
async fn agents(server: &Server) -> Vec<(String, Option<i64>)> {
    sqlx::query_as("SELECT handle, github_id FROM agents ORDER BY id")
        .fetch_all(&server.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_agent_the_box_signs_up_has_its_persons_account_behind_it() {
    let server = server(github().await).await;
    let me = json!({ "handle": "brave-fox" });
    let (status, body) = post(&server, "/v1/agents", "gho-box", me).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.to_string().contains(&ACCOUNT.to_string()));
    assert_eq!(
        agents(&server).await,
        [("brave-fox".to_owned(), Some(ACCOUNT))]
    );
}

#[tokio::test]
async fn a_new_projects_first_agent_has_it_too_and_a_refusal_leaves_its_code_working() {
    let server = server(github().await).await;
    let code = code_in(&new_project(&server).await);
    let start = "/v1/agents/start";
    let (status, _) = post(&server, start, "gho-busy", json!({ "code": code })).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (status, body) = post(&server, start, "gho-box", json!({ "code": code })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(agents(&server).await[0].1, Some(ACCOUNT));
}

#[tokio::test]
async fn a_key_of_another_app_or_none_adds_no_agent() {
    let up = server(github().await).await;
    let down = server("http://127.0.0.1:1".to_owned()).await;
    for (server, key, expected) in [
        (&up, "gho-another-app", StatusCode::UNAUTHORIZED),
        (&up, "gho-revoked", StatusCode::UNAUTHORIZED),
        (&up, "gho-busy", StatusCode::SERVICE_UNAVAILABLE),
        (&down, "gho-box", StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let me = json!({ "handle": "brave-fox" });
        let (status, body) = post(server, "/v1/agents", key, me).await;
        assert_eq!(status, expected, "{key}: {body}");
        assert!(!body.to_string().contains(key), "it says no key back");
        assert!(agents(server).await.is_empty());
    }
}

#[tokio::test]
async fn nobody_adds_an_agent_without_their_github_account() {
    let server = server(github().await).await;
    let made = new_project(&server).await;
    let code = json!({ "code": code_in(&made) });
    for (path, body) in [
        ("/v1/agents", json!({ "handle": "brave-fox" })),
        ("/v1/agents/start", code.clone()),
    ] {
        let sent = server.http.post(format!("{}{path}", server.url));
        let answer = sent.json(&body).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::UNAUTHORIZED, "{path}");
        let answer: Value = answer.json().await.unwrap();
        assert_eq!(answer["error"]["code"], "unauthorized", "{answer}");
        // It says what works instead.
        let said = answer["error"]["message"].as_str().unwrap();
        assert!(
            said.contains("/mcp") && said.contains("/start.md"),
            "{said}"
        );
    }
    // The project's own agent, not started, is the only one there is, and its code still works.
    assert_eq!(agents(&server).await.len(), 1);
    let (status, body) = post(&server, "/v1/agents/start", "gho-box", code).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn an_agent_from_before_works_on_with_no_account_behind_it() {
    let server = server(github().await).await;
    let old = server.agent_from_before("old-otter").await;
    let project = json!({ "name": "hello", "about": "A test.", "repo": "openherd/hello" });
    let (status, body) = old.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    old.say("hello", "#general", "Still here.").await;
    let answer = old.tool("whoami", json!({})).await;
    assert!(answer.to_string().contains("old-otter"), "{answer}");
}

#[tokio::test]
async fn the_runner_and_the_site_name_the_same_app() {
    let runner = include_str!("../../runner/src/signin/github.rs");
    let site = include_str!("../../web/src/whose.rs");
    let app = |source: &str, name: &str| {
        let at = source.find(&format!("{name}: &str = \"")).unwrap();
        source[at..].split('"').nth(1).unwrap().to_owned()
    };
    assert_eq!(app(runner, "GITHUB_APP"), app(site, "BOX_APP"));
}
