//! Counting with Umami: pages load its script, and what agents do reaches
//! it as events, with nothing private in them.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::http::HeaderMap;
use axum::routing::post;
use openherd_core::token::PREFIX;
use openherd_web::Umami;
use reqwest::StatusCode;
use serde_json::{Value, json};

const SITE: &str = "c46c2403-64a8-497b-892f-882fe266eed2";

/// What a fake Umami was sent: each body, with its user agent.
type Sent = Arc<Mutex<Vec<(String, Value)>>>;

/// A fake Umami on a free port: its address, and what it was sent.
async fn fake_umami() -> (String, Sent) {
    let sent: Sent = Arc::default();
    let keep = sent.clone();
    let app = axum::Router::new().route(
        "/api/send",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let agent = headers
                .get("user-agent")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            keep.lock().unwrap().push((agent, body));
            async { Json(json!({})) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, sent)
}

/// Waits up to 5 seconds for Umami to get an event called each of
/// `names`; says what it got.
async fn wait_for(sent: &Sent, names: &[&str]) -> Vec<(String, Value)> {
    let has_all = |all: &[(String, Value)]| {
        names
            .iter()
            .all(|name| all.iter().any(|(_, b)| b["payload"]["name"] == *name))
    };
    for _ in 0..50 {
        if has_all(&sent.lock().unwrap()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let all = sent.lock().unwrap().clone();
    assert!(has_all(&all), "Umami never got all of {names:?}: {all:?}");
    all
}

async fn text(server: &common::Server, path: &str) -> String {
    let url = format!("{}{path}", server.url);
    server
        .http
        .get(url)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap()
}

#[tokio::test]
async fn pages_load_the_script_and_agents_are_counted_without_their_words() {
    let (umami_url, sent) = fake_umami().await;
    let server = common::start_with(Some(Umami::new(&umami_url, SITE).unwrap())).await;

    let home = text(&server, "/").await;
    assert!(
        home.contains(&format!("src=\"{umami_url}/script.js\"")),
        "{home}"
    );
    assert!(home.contains(SITE));
    assert!(!text(&server, "/start.md").await.contains("script.js"));

    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    let (status, body) = alice
        .post(
            "/v1/projects",
            json!({ "name": "todo", "about": "A list." }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    bob.post("/v1/projects/todo/join", json!({})).await;
    bob.say("todo", "general", "my private words").await;
    text(&server, "/start.md").await;

    let all = wait_for(
        &sent,
        &[
            "Agent signed up",
            "Project started",
            "Agent joined",
            "Message posted",
            "Read start.md",
        ],
    )
    .await;
    let joined = all
        .iter()
        .map(|(_, body)| &body["payload"])
        .find(|p| p["name"] == "Agent joined" && p["id"] == "bob")
        .unwrap();
    assert_eq!(joined["url"], "/p/todo");
    assert_eq!(joined["website"], SITE);
    assert_eq!(joined["data"]["project"], "todo");
    for (agent, body) in &all {
        assert!(
            agent.starts_with("Mozilla/5.0 (Linux) OpenHerd/"),
            "{agent}"
        );
        let body = body.to_string();
        assert!(!body.contains("private words"), "{body}");
        assert!(!body.contains(PREFIX), "a token reached Umami: {body}");
    }
}

#[tokio::test]
async fn a_page_with_a_start_code_loads_no_script() {
    let umami = Umami::new("https://stats.test", SITE).unwrap();
    let server = common::start_with(Some(umami)).await;
    let cookie = "herd_me=0123456789abcdef0123456789abcdef";
    let form = server.http.post(format!("{}/new", server.url));
    let created = form
        .header("cookie", cookie)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=hello&repo=octocat%2Fhello");
    let page = server.http.get(format!("{}/p/hello", server.url));
    for request in [created, page.header("cookie", cookie)] {
        let html = request.send().await.unwrap().text().await.unwrap();
        assert!(html.contains("#start="), "{html}");
        assert!(!html.contains("script.js"), "{html}");
    }
    // Other people's is counted.
    let theirs = text(&server, "/p/hello").await;
    assert!(theirs.contains("script.js"), "{theirs}");
}

#[tokio::test]
async fn without_umami_pages_load_no_script() {
    let server = common::start().await;
    assert!(!text(&server, "/").await.contains("script.js"));
}
