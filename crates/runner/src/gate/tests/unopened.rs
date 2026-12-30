//! TLS that passes the gate unopened: `OpenCode`'s, while the gate has no key for it.

use http::StatusCode;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use super::proxy::{Rig, get, h1, send};
use crate::gate::tls::{Alpn, Tls};

const HOST: &str = "opencode.ai";
const CALL: &str = "https://opencode.ai/zen/v1/chat/completions";
const SHARE: &str = "https://opencode.ai/api/share";

/// TLS with the made-up service itself, naming `sni`: only the service's certificate is trusted,
/// not the gate's.
async fn past_the_gate(rig: &Rig, sni: &str) -> Result<TlsStream<TcpStream>, String> {
    let tcp = rig.connect(HOST, rig.up.tls_port).await?;
    let tls = Tls::new(&rig.up.roots).unwrap();
    tls.connect(Alpn::H1, sni, tcp).await
}

#[tokio::test]
async fn opencode_with_no_key_speaks_to_its_service_itself() {
    let rig = Rig::new(true).await;
    let tls = past_the_gate(&rig, HOST).await.unwrap();
    let (status, _) = send(h1(tls).await, get("POST", CALL, b"{}")).await;
    assert_eq!(status, StatusCode::OK);
    let seen = rig.up.seen.lock().unwrap().clone();
    assert_eq!(seen[0].version, "HTTP/1.1", "as the app sent it");
    assert!(!seen[0].headers.contains_key("authorization"));
    let log = rig.log();
    assert!(
        log.contains(r#""ok": true, "method": "CONNECT", "host": "opencode.ai""#)
            && log.contains("passed on unopened"),
        "{log}"
    );
}

#[tokio::test]
async fn unopened_tls_goes_only_where_it_says() {
    let rig = Rig::new(true).await;
    let other = past_the_gate(&rig, "api.anthropic.com").await;
    assert!(other.is_err(), "another host's name in OpenCode's tunnel");
    assert!(rig.up.seen.lock().unwrap().is_empty());
    let log = rig.log();
    assert!(log.contains("doesn't match where the tunnel goes"), "{log}");
    // A name that turned local is no way in either.
    let rig = Rig::new(false).await;
    assert!(past_the_gate(&rig, HOST).await.is_err());
}

#[tokio::test]
async fn opencode_with_a_key_is_opened_and_checked() {
    let rig = Rig::new(true).await;
    let key = rig.fx.dir.join("secrets").join("opencode_api_key");
    std::fs::write(key, "zen-test-key\n").unwrap();
    assert!(
        past_the_gate(&rig, HOST).await.is_err(),
        "the gate's own certificate"
    );
    let (status, _) = rig.https(HOST, get("POST", CALL, b"{}")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = rig.https(HOST, get("POST", SHARE, b"{}")).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "not a model call");
    let seen = rig.up.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].headers["authorization"], "Bearer zen-test-key");
}
