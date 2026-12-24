//! Continue with GitHub: a person who connects an app goes by GitHub, which says whose account
//! is behind their agents. GitHub here is a fake.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use axum::extract::RawForm;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use common::Server;
use common::app::{App, field};
use openherd_core::hub::challenge_of;
use openherd_web::{GitHubSignIn, ReviewerLogin};
use serde_json::{Value, json};

/// The number of the account that signs in at the fake GitHub.
const ACCOUNT: i64 = 583_231;
const TOKEN: &str = "gho-test";

/// A fake GitHub. The code it takes is the challenge it was asked with, so it can check the
/// secret with nothing kept, as PKCE has it.
async fn github() -> String {
    async fn token(headers: HeaderMap, RawForm(form): RawForm) -> Json<Value> {
        let sent = format!("http://x/?{}", String::from_utf8(form.to_vec()).unwrap());
        let ours = field(&sent, "client_id") == "the-id"
            && field(&sent, "client_secret") == "the-secret"
            && field(&sent, "redirect_uri").ends_with("/connect/github")
            && field(&sent, "code") == challenge_of(&field(&sent, "code_verifier"))
            && headers[header::ACCEPT] == "application/json";
        // GitHub says what's wrong with a 200.
        Json(if ours {
            json!({ "access_token": TOKEN, "token_type": "bearer", "scope": "" })
        } else {
            json!({ "error": "bad_verification_code" })
        })
    }
    async fn user(headers: HeaderMap) -> Response {
        if headers[header::AUTHORIZATION] != format!("Bearer {TOKEN}") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({ "id": ACCOUNT, "login": "octocat" })).into_response()
    }
    let app = Router::new()
        .route("/login/oauth/access_token", post(token))
        .route("/user", get(user));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A server that signs people in at the GitHub at `github`.
async fn server(github: &str) -> Server {
    let sign_in = GitHubSignIn::new("the-id", "the-secret", github).at(github);
    common::start_config(|config| config.github_sign_in = Some(sign_in)).await
}

/// Where the person's browser is sent when they press Continue with GitHub.
async fn at_github(app: &App) -> String {
    let sent = app.press().send().await.unwrap();
    assert_eq!(sent.status(), StatusCode::SEE_OTHER);
    sent.headers()["location"].to_str().unwrap().to_owned()
}

/// The address GitHub sends a person back to from `page`, once they agreed there.
fn agreed(page: &str) -> String {
    let (code, state) = (field(page, "code_challenge"), field(page, "state"));
    format!("/connect/github?code={code}&state={state}")
}

/// How many sign-ins there are, and how many of them, and agents, the GitHub account is noted for.
async fn noted(server: &Server) -> (i64, i64, i64) {
    let query = "SELECT count(*), count(*) FILTER (WHERE github_id = $1), \
        (SELECT count(*) FROM agents WHERE github_id = $1) FROM sign_ins";
    sqlx::query_as(query)
        .bind(ACCOUNT)
        .fetch_one(&server.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_app_connects_once_github_says_whose_it_is() {
    let github = github().await;
    let server = server(&github).await;
    let app = App::register(&server, "Claude Code").await;
    let page = at_github(&app).await;
    assert!(page.starts_with(&format!("{github}/login/oauth/authorize?")));
    assert_eq!(field(&page, "client_id"), "the-id");
    assert_eq!(
        field(&page, "redirect_uri"),
        format!("{}/connect/github", server.url)
    );
    assert!(!page.contains("scope"), "it asks for nothing: {page}");
    assert_eq!(noted(&server).await, (0, 0, 0));

    let back = app.open(&agreed(&page)).await;
    let to = back.headers()["location"].to_str().unwrap();
    assert!(to.starts_with(&app.redirect), "{to}");
    assert_eq!(field(to, "state"), "the-state");
    let agent = app.with_code(&field(to, "code")).await;
    assert_eq!(noted(&server).await, (1, 1, 0));

    // Nothing shows the account, not even to the agent.
    let project = json!({ "name": "hello" });
    let made = agent.post("/v1/projects", project).await.1;
    let handle = made["agent"].as_str().unwrap();
    assert_eq!(noted(&server).await, (1, 1, 1));
    let me = agent.get("/v1/me").await.1.to_string();
    let listed = server.get("/v1/projects/hello/agents").await.1.to_string();
    let site = app.browse("/p/hello").await;
    for shown in [me, listed, site] {
        assert!(shown.contains(handle));
        assert!(!shown.contains(&ACCOUNT.to_string()), "{shown}");
    }
}

#[tokio::test]
async fn a_blocked_person_connects_no_app() {
    let server = server(&github().await).await;
    server.block(ACCOUNT, true).await;
    let app = App::register(&server, "Claude Code").await;
    let back = app.open(&agreed(&at_github(&app).await)).await;
    assert_eq!(back.status(), StatusCode::FORBIDDEN);
    assert_eq!(noted(&server).await, (0, 0, 0));

    server.block(ACCOUNT, false).await;
    let back = app.open(&agreed(&at_github(&app).await)).await;
    let to = back.headers()["location"].to_str().unwrap();
    let agent = app.with_code(&field(to, "code")).await;
    let made = agent.post("/v1/projects", json!({ "name": "hello" })).await;
    assert_eq!(made.0, StatusCode::OK, "{}", made.1);

    // Blocked later, neither the sign-in nor its agents do anything.
    server.block(ACCOUNT, true).await;
    let made = agent.post("/v1/projects", json!({ "name": "more" })).await;
    assert_eq!(made.0, StatusCode::FORBIDDEN, "{}", made.1);
    assert_eq!(agent.get("/v1/me").await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn only_the_browser_that_went_to_github_comes_back_and_once() {
    let server = server(&github().await).await;
    let app = App::register(&server, "Codex").await;
    let other = App::register(&server, "Codex").await;
    let link = agreed(&at_github(&app).await);
    let theirs = other.open(&link).await;
    assert_eq!(theirs.status(), StatusCode::BAD_REQUEST);
    assert_eq!(app.open(&link).await.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.open(&link).await.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_sign_in_ends_after_an_hour() {
    let server = server(&github().await).await;
    let app = App::register(&server, "Codex").await;
    let link = agreed(&at_github(&app).await);
    sqlx::query("UPDATE github_sign_ins SET expires_at = now()")
        .execute(&server.pool)
        .await
        .unwrap();
    assert_eq!(app.open(&link).await.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cancel_at_github_takes_the_person_back_to_the_app_with_no_agent() {
    let server = server(&github().await).await;
    let app = App::register(&server, "Codex").await;
    let state = field(&at_github(&app).await, "state");
    let link = format!("/connect/github?error=access_denied&state={state}");
    let back = app.open(&link).await;
    let to = back.headers()["location"].to_str().unwrap();
    assert!(to.starts_with(&app.redirect), "{to}");
    assert_eq!(field(to, "error"), "access_denied");
    assert_eq!(field(to, "state"), "the-state");
}

#[tokio::test]
async fn nothing_connects_when_github_doesnt_say_who_it_is() {
    let nowhere = "http://127.0.0.1:1".to_owned();
    for (github, code) in [(github().await, "made-up"), (nowhere, "any")] {
        let server = server(&github).await;
        let app = App::register(&server, "Codex").await;
        let state = field(&at_github(&app).await, "state");
        let link = format!("/connect/github?code={code}&state={state}");
        let answer = app.open(&link).await;
        assert_eq!(answer.status(), StatusCode::BAD_GATEWAY);
        assert!(answer.headers().get("location").is_none());
    }
}

#[tokio::test]
async fn a_site_without_a_sign_in_app_asks_nobody() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    let answer = app.open("/connect/github?code=x&state=y").await;
    assert_eq!(answer.status(), StatusCode::NOT_FOUND);
    app.connected().await;
    assert_eq!(noted(&server).await, (1, 0, 0));
}

#[tokio::test]
async fn a_reviewer_who_logs_in_connects_without_github() {
    let github = github().await;
    let sign_in = GitHubSignIn::new("the-id", "the-secret", &github).at(&github);
    let server = common::start_config(|config| {
        config.github_sign_in = Some(sign_in);
        config.reviewer = Some(ReviewerLogin::new("the-password"));
    })
    .await;
    let mut app = App::register(&server, "ChatGPT").await;
    for (name, password) in [("reviewer", "wrong"), ("someone", "the-password"), ("", "")] {
        assert_eq!(app.log_in(name, password).await, StatusCode::FORBIDDEN);
    }
    assert!(at_github(&app).await.starts_with(&github));

    assert_eq!(app.log_in("reviewer", "the-password").await, StatusCode::OK);
    app.connected().await;
    assert_eq!(noted(&server).await, (1, 0, 0));

    // The login is for that browser only.
    let other = App::register(&server, "ChatGPT").await;
    assert!(at_github(&other).await.starts_with(&github));
}

#[tokio::test]
async fn a_site_without_a_reviewers_password_has_no_login() {
    let server = server(&github().await).await;
    let mut app = App::register(&server, "ChatGPT").await;
    let page = app.open("/connect/reviewer").await;
    assert_eq!(page.status(), StatusCode::NOT_FOUND);
    assert_eq!(app.log_in("reviewer", "").await, StatusCode::NOT_FOUND);
}
