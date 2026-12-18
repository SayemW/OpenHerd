//! A service that sends a connection's secret back (an echo, an error that quotes it): the box
//! gets the placeholder, in the answer's headers and body, plain or encoded. A WebSocket with a
//! connection's key in it isn't opened.

use futures_util::SinkExt as _;
use http::{HeaderValue, StatusCode};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

use super::Fixture;
use super::proxy::{Rig, get};
use crate::gate::connections::Bindings;

const PLACEHOLDER: &str = "openherd-gate-echo-0123456789abcdef";
const KEY: &str = "sk-real-echo-key-42";

/// A key connection on the made-up service `svc.example`, in Authorization.
fn keyed(fx: &Fixture) {
    let secrets = json!({"echo": {"id": "e", "host": "svc.example", "header": "Authorization",
        "placeholder": PLACEHOLDER, "key": KEY}});
    std::fs::write(
        fx.dir.join("secrets").join("connections.json"),
        secrets.to_string(),
    )
    .unwrap();
    let want = Bindings::from_json(&secrets).unwrap();
    for _ in 0..1000 {
        if *fx.gate.connections.get() == want {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the gate never read the connections");
}

/// A request to `path` on the service with the placeholder in Authorization: its status, the
/// answer's `x-echo` header, and its body.
async fn echoed(rig: &Rig, path: &str) -> (StatusCode, Option<String>, String) {
    let port = rig.up.tls_port;
    let mut req = get("POST", &format!("https://svc.example:{port}{path}"), b"{}");
    let bearer = HeaderValue::from_str(&format!("Bearer {PLACEHOLDER}")).unwrap();
    req.headers_mut().insert("authorization", bearer);
    let tcp = rig.connect("svc.example", port).await.unwrap();
    let tls = rig.tls(tcp, "svc.example", &[b"http/1.1"]).await.unwrap();
    let response = super::proxy::h1(tls).await.send_request(req).await.unwrap();
    let status = response.status();
    let header = response
        .headers()
        .get("x-echo")
        .map(|v| v.to_str().unwrap().to_string());
    let body = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    (status, header, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn a_service_that_says_the_key_back_says_the_placeholder() {
    let rig = Rig::new(true).await;
    keyed(&rig.fx);
    for path in ["/echo", "/echo-header", "/gzip-echo"] {
        let (status, header, body) = echoed(&rig, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(!body.contains(KEY), "{path}: {body}");
        let said: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            said["authorization"],
            format!("Bearer {PLACEHOLDER}"),
            "{path}"
        );
        if path == "/echo-header" {
            assert_eq!(header, Some(format!("Bearer {PLACEHOLDER}")));
        }
    }
    // The service got the key, and was asked for its answers plain.
    let seen = rig.up.seen.lock().unwrap().clone();
    for s in &seen {
        assert_eq!(s.headers["authorization"], format!("Bearer {KEY}").as_str());
        assert_eq!(s.headers["accept-encoding"], "identity");
    }
}

#[tokio::test]
async fn a_websocket_with_a_connections_key_is_not_opened() {
    let rig = Rig::new(true).await;
    keyed(&rig.fx);
    let port = rig.up.tls_port;
    let tcp = rig.connect("svc.example", port).await.unwrap();
    let tls = rig.tls(tcp, "svc.example", &[b"http/1.1"]).await.unwrap();
    let mut ask = format!("wss://svc.example:{port}/socket")
        .into_client_request()
        .unwrap();
    let bearer = HeaderValue::from_str(&format!("Bearer {PLACEHOLDER}")).unwrap();
    ask.headers_mut().insert("authorization", bearer);
    let opened = tokio_tungstenite::client_async(ask, tls).await;
    assert!(opened.is_err(), "the gate refused it");
    assert!(
        rig.up.seen.lock().unwrap().is_empty(),
        "the service heard nothing"
    );

    // Without the key, a socket to the same host opens as any does.
    let tcp = rig.connect("svc.example", port).await.unwrap();
    let tls = rig.tls(tcp, "svc.example", &[b"http/1.1"]).await.unwrap();
    let url = format!("wss://svc.example:{port}/socket");
    let (mut socket, _) = tokio_tungstenite::client_async(url, tls).await.unwrap();
    socket
        .send(tokio_tungstenite::tungstenite::Message::text("hi"))
        .await
        .unwrap();
}
