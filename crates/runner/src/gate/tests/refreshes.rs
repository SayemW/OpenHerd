//! The gate's own requests for a connection's sign-in go where the box's may: a token URL on a
//! local or private address isn't asked, whatever the sign-in names.

use std::net::TcpListener;
use std::sync::Arc;

use serde_json::json;

use super::Fixture;
use super::connections::{LINEAR, connect, linear, send};
use crate::gate::fetch::Fetch;
use crate::gate::rules::Verdict;
use crate::gate::tls::Tls;
use crate::paths::now;

#[test]
fn a_sign_in_is_not_refreshed_at_a_local_address() {
    // Something on this computer that would hear the gate, if it asked.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let handle = runtime.handle().clone();
    // As on the gate, where the rules run on the runtime's blocking threads.
    let _on_the_runtime = runtime.enter();
    let fx = Fixture::reaching(
        |_| {},
        |net| {
            let tls = Arc::new(Tls::new(&Tls::web_roots()).unwrap());
            Some(Box::new(Fetch::new(net, tls, handle)))
        },
    );
    fx.names.set("token.inside.example", &["127.0.0.1"]);
    let bearer = format!("Bearer {LINEAR}");
    for (i, token_url) in [
        format!("https://127.0.0.1:{port}/token"),
        format!("https://token.inside.example:{port}/token"),
        "https://10.1.2.3/token".to_string(),
        "https://[::1]/token".to_string(),
        "https://169.254.169.254/token".to_string(),
    ]
    .into_iter()
    .enumerate()
    {
        // Its access token ended: only a refresh would let a request through. A name of its
        // own each time, so none is held back as one that just failed.
        let mut sign_in =
            linear(&format!("sign-in-{i}"), "refresh-1", now() - 10.0)["linear"].clone();
        sign_in["oauth"]["token_url"] = json!(token_url);
        connect(&fx, &json!({ format!("linear{i}"): sign_in }));
        let headers = [("authorization", bearer.as_str())];
        let (verdict, _) = send(
            &fx,
            "POST",
            "https://mcp.linear.example/mcp",
            &headers,
            "{}",
        );
        assert!(
            matches!(verdict, Verdict::Refuse(_)),
            "{token_url}: {verdict:?}"
        );
        assert!(listener.accept().is_err(), "{token_url}: the gate asked");
    }
}
