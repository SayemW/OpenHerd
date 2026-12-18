//! MCP's OAuth sign-in against a made-up service and browser: discovery, registration, the
//! browser's way back with a code, and the tokens the gate gets.

use std::io::{Read as _, Write as _};

use serde_json::{Value, json};

use super::{no_key, open, reply, sent, wanted, web};
use crate::connect::made;
use crate::connect::net::{Ask, Reply};
use crate::connect::store::SignIn;
use crate::paths::with_state;

/// The made-up OAuth service's answers.
fn oauth_service(ask: &Ask) -> Reply {
    let json = |v: Value| reply(200, "application/json", &[], &v);
    match (ask.method, ask.url.as_str()) {
        ("POST", "https://mcp.linear.example/mcp")
            if sent(ask, "authorization") == Some("Bearer at-1") =>
        {
            open()
        }
        ("POST", "https://mcp.linear.example/mcp") => reply(
            401,
            "",
            &[(
                "WWW-Authenticate",
                r#"Bearer resource_metadata="https://mcp.linear.example/.well-known/oauth-protected-resource/mcp""#,
            )],
            &Value::Null,
        ),
        ("GET", "https://mcp.linear.example/.well-known/oauth-protected-resource/mcp") => {
            json(json!({
            "resource": "https://mcp.linear.example/mcp",
            "authorization_servers": ["https://auth.linear.example"],
            "scopes_supported": ["read", "write"]}))
        }
        ("GET", "https://auth.linear.example/.well-known/oauth-authorization-server") => {
            json(json!({
            "issuer": "https://auth.linear.example",
            "authorization_endpoint": "https://auth.linear.example/authorize",
            "token_endpoint": "https://auth.linear.example/token",
            "registration_endpoint": "https://auth.linear.example/register",
            "code_challenge_methods_supported": ["S256"]}))
        }
        ("POST", "https://auth.linear.example/register") => {
            reply(201, "application/json", &[], &json!({"client_id": "app-1"}))
        }
        ("POST", "https://auth.linear.example/token") => json(
            json!({"access_token": "at-1", "refresh_token": "rt-1", "expires_in": 3600, "token_type": "Bearer"}),
        ),
        _ => reply(404, "", &[], &Value::Null),
    }
}

/// A made-up browser: signs in at the link, and comes back to its redirect with a code.
fn browser(link: &str) {
    let query = link.split_once('?').unwrap().1;
    let fields = crate::gate::form(query.as_bytes());
    let get = |k: &str| {
        fields
            .iter()
            .find(|(f, _)| f == k)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    assert!(link.starts_with("https://auth.linear.example/authorize?"));
    assert_eq!(
        (
            get("response_type"),
            get("client_id"),
            get("code_challenge_method")
        ),
        ("code".into(), "app-1".into(), "S256".into())
    );
    assert_eq!(
        (get("resource"), get("scope")),
        ("https://mcp.linear.example/mcp".into(), "read write".into())
    );
    let back = format!("/callback?code=the-code&state={}", get("state"));
    let port: u16 = get("redirect_uri")
        .rsplit(':')
        .next()
        .unwrap()
        .trim_end_matches("/callback")
        .parse()
        .unwrap();
    std::thread::spawn(move || {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {back} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut page = String::new();
        let _ = s.read_to_string(&mut page);
    });
}

#[test]
fn an_oauth_server_signs_in_in_the_browser_and_the_gate_gets_the_tokens() {
    with_state(|_| {
        let net = web(oauth_service);
        let super::super::Got { plug, secret, .. } = made(
            &wanted("linear", "https://mcp.linear.example/mcp"),
            &net,
            &no_key,
            &browser,
        )
        .unwrap();
        assert_eq!(
            (plug.auth, plug.header.as_deref()),
            (SignIn::OAuth, Some("Authorization"))
        );
        let oauth = secret.as_ref().unwrap().oauth.clone().unwrap();
        assert_eq!(
            (oauth.token_url.as_str(), oauth.client_id.as_str()),
            ("https://auth.linear.example/token", "app-1")
        );
        assert_eq!(
            (oauth.access_token.as_str(), oauth.refresh_token.as_deref()),
            ("at-1", Some("rt-1"))
        );
        assert_eq!(
            oauth.resource.as_deref(),
            Some("https://mcp.linear.example/mcp")
        );
        let asked = net.asked.borrow();
        let register = asked.iter().find(|a| a.url.ends_with("/register")).unwrap();
        let app: Value = serde_json::from_str(&register.body).unwrap();
        assert_eq!(app["token_endpoint_auth_method"], "none");
        assert!(
            app["redirect_uris"][0]
                .as_str()
                .unwrap()
                .starts_with("http://127.0.0.1:")
        );
        let token = asked.iter().find(|a| a.url.ends_with("/token")).unwrap();
        for field in [
            "grant_type=authorization_code",
            "code=the-code",
            "client_id=app-1",
            "code_verifier=",
            "resource=https%3A%2F%2Fmcp.linear.example%2Fmcp",
        ] {
            assert!(token.body.contains(field), "{field} in {}", token.body);
        }
        let boxed = serde_json::to_string(&plug).unwrap();
        assert!(
            !boxed.contains("at-1") && !boxed.contains("rt-1"),
            "the box gets no token"
        );
    });
}
