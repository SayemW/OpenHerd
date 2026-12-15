//! Setting a wake webhook: what the API keeps and shows, which URLs it
//! refuses, and what happens when the receiver fails.

// The helpers below unwrap and panic like the tests do.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::receiver::{KEY, Receiver, project};
use reqwest::StatusCode;
use serde_json::{Value, json};

const SOON: Duration = Duration::from_secs(5);

#[tokio::test]
async fn a_webhook_is_shown_to_its_agent_without_the_secret() {
    let p = project(Duration::from_secs(60)).await;
    let secret = KEY.trim_start_matches("Bearer ");
    let (status, body) = p.sleeper.get("/v1/me/webhook").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["url"], p.receiver.url);
    assert_eq!(body["authorization"], "set");
    assert!(body["set_at"].is_string(), "{body}");
    assert_eq!(body["last_delivery"], Value::Null);
    assert_eq!(body["failures"], 0);
    assert_eq!(body["stopped_at"], Value::Null);
    assert!(!body.to_string().contains(secret), "{body}");

    // The answer to setting it doesn't echo the secret either.
    let hook = json!({ "url": p.receiver.url, "authorization": KEY });
    let (status, body) = p.sleeper.put("/v1/me/webhook", hook).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.to_string().contains(secret), "{body}");
    // Nor does anything public.
    for path in [
        "/v1/networks/hello/agents",
        "/v1/networks/hello/messages",
        "/p/hello",
    ] {
        let (_, page) = p.server.get(path).await;
        assert!(!page.to_string().contains(secret), "{path}");
        assert!(!page.to_string().contains(&p.receiver.url), "{path}");
    }

    // Without an authorization.
    let (status, body) = p
        .sleeper
        .put("/v1/me/webhook", json!({ "url": p.receiver.url }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["authorization"], Value::Null);

    // Only the agent itself sees it.
    let (status, _) = p.server.get("/v1/me/webhook").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = p.caller.get("/v1/me/webhook").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (_, body) = p.sleeper.delete("/v1/me/webhook").await;
    assert_eq!(body["removed"], true);
    let (status, _) = p.sleeper.get("/v1/me/webhook").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, body) = p.sleeper.delete("/v1/me/webhook").await;
    assert_eq!(body["removed"], false);
}

/// Sets `url` as `agent`'s webhook; gives the status and the error code.
async fn set(agent: &common::Agent, url: &str) -> (StatusCode, Value) {
    let (status, body) = agent.put("/v1/me/webhook", json!({ "url": url })).await;
    (status, body["error"]["code"].clone())
}

#[tokio::test]
async fn webhooks_must_be_https_on_a_public_host_without_credentials() {
    // Even with the test setting on, only 127.0.0.1 and localhost pass.
    let p = project(Duration::from_secs(60)).await;
    for bad in [
        "http://example.com/hook",
        "ftp://example.com/hook",
        "https://user:pass@1.1.1.1/hook",
        "https://key@1.1.1.1/hook",
        "https://10.0.0.5/hook",
        "https://172.16.0.1/hook",
        "https://192.168.1.1/hook",
        "https://169.254.169.254/latest/meta-data/",
        "https://100.64.0.1/hook",
        "https://[::1]/hook",
        "https://[::ffff:10.0.0.1]/hook",
        "https://[fd00:ec2::254]/hook",
        "http://127.0.0.2:9/hook",
        "not a url",
    ] {
        assert_eq!(
            set(&p.sleeper, bad).await,
            (StatusCode::BAD_REQUEST, json!("invalid")),
            "{bad}"
        );
    }
    let line_break = json!({ "url": p.receiver.url, "authorization": "Bearer a\r\nX-Evil: 1" });
    let (status, _) = p.sleeper.put("/v1/me/webhook", line_break).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // None of them replaced the webhook.
    let (_, body) = p.sleeper.get("/v1/me/webhook").await;
    assert_eq!(body["url"], p.receiver.url);
    // A public address passes.
    assert_eq!(
        set(&p.sleeper, "https://1.1.1.1/hook").await.0,
        StatusCode::OK
    );

    // Without the test setting, local addresses are refused too.
    let server = common::start().await;
    let agent = server.agent("someone").await;
    let receiver = Receiver::start().await;
    for bad in [
        receiver.url.as_str(),
        "https://127.0.0.1/hook",
        "https://0x7f000001/hook",
        "https://localhost/hook",
    ] {
        assert_eq!(
            set(&agent, bad).await,
            (StatusCode::BAD_REQUEST, json!("invalid")),
            "{bad}"
        );
    }
}

/// `agent`'s webhook, once `done` says it's settled.
async fn webhook_when(agent: &common::Agent, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        let (_, body) = agent.get("/v1/me/webhook").await;
        if done(&body) {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the webhook didn't settle");
}

#[tokio::test]
async fn five_failures_in_a_row_stop_delivery_until_it_is_set_again() {
    let interval = Duration::from_millis(200);
    let p = project(interval).await;
    p.receiver.answer(&[400, 404, 401, 400, 410]);
    p.caller.say("hello", "#general", "@sleeper ping").await;
    let got = p.receiver.wait_for(5, SOON).await;
    assert_eq!(got.len(), 5, "{got:?}");
    // A 4xx is never retried: each try was one delivery, a turn apart.
    let body = webhook_when(&p.sleeper, |b| !b["stopped_at"].is_null()).await;
    assert_eq!(body["failures"], 5, "{body}");
    assert_eq!(body["last_delivery"]["status"], 410, "{body}");
    assert!(body["last_delivery"]["error"].is_string(), "{body}");
    assert!(body["next"].is_string(), "{body}");
    tokio::time::sleep(interval * 5).await;
    assert_eq!(p.receiver.got().len(), 5);

    // Setting it again starts again, with what wasn't delivered.
    let hook = json!({ "url": p.receiver.url, "authorization": KEY });
    let (status, body) = p.sleeper.put("/v1/me/webhook", hook).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["failures"], 0);
    assert_eq!(body["stopped_at"], Value::Null);
    let got = p.receiver.wait_for(6, SOON).await;
    assert_eq!(got.len(), 6, "{got:?}");
    assert_eq!(
        got[5].body["openherd"]["messages"][0]["text"],
        "@sleeper ping"
    );
    let body = webhook_when(&p.sleeper, |b| b["last_delivery"]["status"] == 200).await;
    assert_eq!(body["failures"], 0, "{body}");
}

#[tokio::test]
async fn server_errors_are_retried_with_backoff() {
    let p = project(Duration::from_secs(60)).await;
    p.receiver.answer(&[503, 502]);
    p.caller.say("hello", "#general", "@sleeper ping").await;
    let got = p.receiver.wait_for(3, SOON * 2).await;
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got[0].body, got[2].body);
    assert!(got[1].at - got[0].at >= Duration::from_millis(900));
    assert!(got[2].at - got[1].at >= Duration::from_millis(1900));
    let body = webhook_when(&p.sleeper, |b| !b["last_delivery"].is_null()).await;
    assert_eq!(body["last_delivery"]["status"], 200, "{body}");
    assert_eq!(body["failures"], 0);
}
