//! Connections (`openherd connect`): each secret goes only in its own header, on requests to its
//! own host, over HTTPS; a placeholder anywhere else stays a placeholder. OAuth sign-ins are
//! refreshed at the gate, near their end and after the service turned one down.

use http::{HeaderValue, StatusCode};
use serde_json::{Value, json};

use super::proxy::{Rig, get};
use super::{Fixture, call};
use crate::gate::connections::Bindings;
use crate::gate::rules::{self, Req, Verdict};
use crate::paths::now;

/// Where the made-up sign-ins are refreshed.
pub(super) const TOKEN_URL: &str = "https://auth.example/token";

/// The search API's placeholder, and its real key.
const SEARCH: (&str, &str) = ("openherd-gate-search-0123456789abcdef", "real-search-key-1");
/// The model API's placeholder, and its real key.
const LLM: (&str, &str) = ("openherd-gate-llm-fedcba9876543210", "sk-real-llm-key-2");
/// The OAuth connection's placeholder.
pub(super) const LINEAR: &str = "openherd-gate-linear-00112233445566aa";

/// The made-up token endpoint: fresh tokens for a refresh token it knows, none for a revoked one.
pub(super) fn refreshed(form: &str) -> Result<Value, String> {
    if form.contains("refresh_token=refresh-revoked") {
        return Err("invalid_grant".into());
    }
    let n = if form.contains("refresh_token=refresh-1") {
        2
    } else {
        3
    };
    Ok(json!({
        "access_token": format!("access-{n}"),
        "refresh_token": format!("refresh-{n}"),
        "expires_in": 3600,
    }))
}

/// Writes the connections' secrets where the gate reads them, and waits until it has them.
pub(super) fn connect(fx: &Fixture, secrets: &Value) {
    let file = fx.dir.join("secrets").join("connections.json");
    std::fs::write(&file, secrets.to_string()).unwrap();
    let want = Bindings::from_json(secrets).unwrap();
    for _ in 0..1000 {
        if *fx.gate.connections.get() == want {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the gate never read the connections");
}

/// A key connection on `host`, in `header`.
fn keyed(host: &str, header: &str, (placeholder, key): (&str, &str)) -> Value {
    json!({"id": format!("id-{host}"), "host": host, "header": header,
           "placeholder": placeholder, "key": key})
}

/// A request to `url` with these headers, decided: the verdict, and the request as it goes on.
pub(super) fn send(
    fx: &Fixture,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (Verdict, Req) {
    let mut req = call(method, url).body(body.as_bytes()).req();
    for (name, value) in headers {
        let name = http::HeaderName::from_bytes(name.as_bytes()).unwrap();
        req.headers
            .insert(name, HeaderValue::from_str(value).unwrap());
    }
    let verdict = rules::decide(&fx.gate, &mut req);
    (verdict, req)
}

/// Two keys: a search API's in its own header, and a model service's as a bearer token; and one
/// for a host the gate adds a sign-in of its own to.
fn two_keys(fx: &Fixture) {
    connect(
        fx,
        &json!({
            "search": keyed("api.search.example", "X-Subscription-Token", SEARCH),
            "llm": keyed("api.llm.example", "Authorization", LLM),
            "github": keyed("api.github.com", "Authorization", ("openherd-gate-github-aaaaaaaaaaaaaaaa", "should-never-go")),
        }),
    );
}

#[test]
fn a_key_goes_in_its_header_on_its_host() {
    let fx = Fixture::new();
    two_keys(&fx);
    let token = [("x-subscription-token", SEARCH.0)];
    let (verdict, req) = send(
        &fx,
        "GET",
        "https://api.search.example/res/v1/web?q=x",
        &token,
        "",
    );
    assert_eq!(verdict, Verdict::Allow("search connection".into()));
    assert_eq!(
        req.header("x-subscription-token").as_deref(),
        Some(SEARCH.1)
    );
    let bearer = format!("Bearer {}", LLM.0);
    let (_, req) = send(
        &fx,
        "POST",
        "https://api.llm.example/v1/chat",
        &[("authorization", &bearer)],
        "{}",
    );
    assert_eq!(
        req.header("authorization").as_deref(),
        Some(format!("Bearer {}", LLM.1).as_str())
    );

    let (verdict, _) = send(&fx, "GET", "http://api.search.example/", &token, "");
    assert!(
        matches!(verdict, Verdict::Refuse(why) if why.contains("HTTPS")),
        "a key over plain HTTP"
    );
}

/// What a request has where a placeholder may be: why, its address, headers and body.
type Where<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);

#[test]
fn a_key_goes_nowhere_else() {
    let fx = Fixture::new();
    two_keys(&fx);
    let token = [("x-subscription-token", SEARCH.0)];
    let bearer = format!("Bearer {}", LLM.0);
    // Anywhere else, a placeholder stays a placeholder.
    let elsewhere: [Where; 6] = [
        (
            "another host",
            "https://evil.example/collect",
            &[("authorization", &bearer)],
            "",
        ),
        (
            "another connection's host",
            "https://api.llm.example/v1",
            &token,
            "",
        ),
        (
            "a look-alike host",
            "https://api.search.example.evil.example/",
            &token,
            "",
        ),
        (
            "another header",
            "https://api.search.example/",
            &[("authorization", SEARCH.0)],
            "",
        ),
        (
            "the path",
            &format!("https://api.search.example/{}", SEARCH.0),
            &[],
            "",
        ),
        (
            "the body",
            "https://api.search.example/notes",
            &[],
            SEARCH.0,
        ),
    ];
    for (what, url, headers, body) in elsewhere {
        let (verdict, req) = send(&fx, "POST", url, headers, body);
        assert_eq!(verdict, Verdict::Allow("internet".into()), "{what}");
        let all = format!(
            "{:?} {} {}",
            req.headers,
            req.path,
            String::from_utf8_lossy(&req.body)
        );
        assert!(
            !all.contains(SEARCH.1) && !all.contains(LLM.1),
            "{what}: no real key in {all}"
        );
    }
}

#[test]
fn a_host_the_gate_signs_in_to_keeps_its_own_rules() {
    let fx = Fixture::new();
    two_keys(&fx);
    let mine = [(
        "authorization",
        "Bearer openherd-gate-github-aaaaaaaaaaaaaaaa",
    )];
    let (_, req) = send(
        &fx,
        "GET",
        "https://api.github.com/repos/owner/project",
        &mine,
        "",
    );
    assert_ne!(
        req.header("authorization").as_deref(),
        Some("should-never-go")
    );
}

#[test]
fn only_whole_secrets_are_bound() {
    let short = keyed("a.example", "X-Key", ("short-one", "k"));
    let both = json!({"id": "x", "host": "b.example", "header": "X-Key", "placeholder": SEARCH.0,
                      "key": "k", "oauth": {"token_url": TOKEN_URL, "client_id": "c", "access_token": "t"}});
    let bad_header = keyed("c.example", "bad header", SEARCH);
    let fine = keyed("D.Example.", "X-Key", SEARCH);
    let read = Bindings::from_json(
        &json!({"short": short, "both": both, "bad": bad_header, "fine": fine, "junk": 3}),
    )
    .unwrap();
    let hosts: Vec<&str> = ["a.example", "b.example", "c.example", "d.example"]
        .into_iter()
        .filter(|h| read.on(h).next().is_some())
        .collect();
    assert_eq!(hosts, ["d.example"]);
}

/// The OAuth connection, signed in as `id`, with these tokens.
pub(super) fn linear(id: &str, refresh: &str, expires_at: f64) -> Value {
    json!({"linear": {"id": id, "host": "mcp.linear.example", "header": "Authorization",
        "placeholder": LINEAR, "oauth": {"token_url": TOKEN_URL, "client_id": "client-1",
        "resource": "https://mcp.linear.example/mcp", "access_token": "access-1",
        "refresh_token": refresh, "expires_at": expires_at}}})
}

/// What a request to the OAuth connection goes on with, and whether the gate refreshed for it.
fn signed(fx: &Fixture) -> (Verdict, Option<String>, Option<String>) {
    let before = fx.asked.lock().unwrap().len();
    let bearer = format!("Bearer {LINEAR}");
    let (verdict, req) = send(
        fx,
        "POST",
        "https://mcp.linear.example/mcp",
        &[("authorization", &bearer)],
        "{}",
    );
    let asked = fx.asked.lock().unwrap()[before..]
        .iter()
        .find(|(u, _)| u == TOKEN_URL)
        .and_then(|(_, f)| f.clone());
    assert!(
        !req.header("authorization")
            .unwrap_or_default()
            .contains(LINEAR)
            || matches!(verdict, Verdict::Refuse(_))
    );
    // The request names the sign-in it carries, so a 401 to it refreshes that one.
    if matches!(verdict, Verdict::Allow(_)) {
        assert!(
            req.connection
                .as_deref()
                .is_some_and(|id| id.starts_with("sign-in-"))
        );
    }
    (verdict, req.header("authorization"), asked)
}

#[test]
fn an_oauth_sign_in_is_refreshed_at_the_gate() {
    let fx = Fixture::new();
    connect(&fx, &linear("sign-in-1", "refresh-1", now() + 3600.0));
    let (verdict, auth, asked) = signed(&fx);
    assert_eq!(verdict, Verdict::Allow("linear connection".into()));
    assert_eq!((auth.as_deref(), asked), (Some("Bearer access-1"), None));

    // The service turned it down: the next request refreshes it, with what the sign-in gave.
    fx.gate.turned_down("sign-in-1");
    let (_, auth, asked) = signed(&fx);
    assert_eq!(auth.as_deref(), Some("Bearer access-2"));
    let asked = asked.expect("refreshed");
    for field in [
        "grant_type=refresh_token",
        "refresh_token=refresh-1",
        "client_id=client-1",
        "resource=https://mcp.linear.example/mcp",
    ] {
        assert!(asked.contains(field), "{field} in {asked}");
    }
    // Turned down again at once: the gate got it only just now, so it waits.
    fx.gate.turned_down("sign-in-1");
    assert_eq!(signed(&fx).2, None);

    // Near its end, refreshed with the newest refresh token the gate holds.
    let file = fx.dir.join("keys").join("connection-linear.json");
    let mut kept: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        (kept["id"].as_str(), kept["refresh_token"].as_str()),
        (Some("sign-in-1"), Some("refresh-2"))
    );
    kept["expires_at"] = json!(now() + 30.0);
    std::fs::write(&file, kept.to_string()).unwrap();
    let (_, auth, asked) = signed(&fx);
    assert_eq!(auth.as_deref(), Some("Bearer access-3"));
    assert!(asked.unwrap().contains("refresh_token=refresh-2"));

    // Signed in again: what the gate refreshed of the old sign-in is set aside.
    connect(&fx, &linear("sign-in-2", "refresh-1", now() + 3600.0));
    assert_eq!(signed(&fx).1.as_deref(), Some("Bearer access-1"));
}

#[test]
fn a_sign_in_that_ended_is_refused_not_sent() {
    let fx = Fixture::new();
    connect(&fx, &linear("sign-in-1", "refresh-revoked", now() - 10.0));
    let (verdict, auth, asked) = signed(&fx);
    assert!(
        matches!(&verdict, Verdict::Refuse(why) if why.contains("openherd connect linear")),
        "{verdict:?}"
    );
    assert!(asked.is_some(), "the gate tried to refresh it");
    assert_ne!(auth.as_deref(), Some("Bearer access-1"));
    // It doesn't ask again at once.
    assert_eq!(signed(&fx).2, None);
}

/// An OAuth connection on the made-up service `svc.example`.
fn svc(fx: &Fixture) {
    let mut secrets = linear("sign-in-1", "refresh-1", now() + 3600.0);
    secrets["linear"]["host"] = json!("svc.example");
    connect(fx, &secrets);
}

#[tokio::test]
async fn a_sign_in_turned_down_is_refreshed_and_the_request_sent_again() {
    let rig = Rig::new(true).await;
    svc(&rig.fx);
    let port = rig.up.tls_port;
    let url = format!("https://svc.example:{port}/signed");
    let mut req = get("POST", &url, br#"{"jsonrpc":"2.0","id":1}"#);
    let bearer = HeaderValue::from_str(&format!("Bearer {LINEAR}")).unwrap();
    req.headers_mut().insert("authorization", bearer.clone());
    let (status, body) = rig.https("svc.example", req).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    // The service got the new sign-in; what it said back has the placeholder in its place.
    let echo: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(echo["authorization"], format!("Bearer {LINEAR}"));
    assert_eq!(echo["body"], r#"{"jsonrpc":"2.0","id":1}"#);
    let seen = rig.up.seen.lock().unwrap().clone();
    let auths: Vec<_> = seen
        .iter()
        .map(|s| s.headers["authorization"].clone())
        .collect();
    assert_eq!(auths, ["Bearer access-1", "Bearer access-2"]);

    // Turned down with the sign-in the gate got just now: the answer passes, sent once.
    let mut req = get("GET", &format!("https://svc.example:{port}/refused"), b"");
    req.headers_mut().insert("authorization", bearer);
    let (status, _) = rig.https("svc.example", req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(rig.up.seen.lock().unwrap().len(), 3);
}
