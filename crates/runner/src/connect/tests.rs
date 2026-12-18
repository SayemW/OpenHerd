//! `openherd connect` against made-up services: how each kind of connection is found out and
//! kept, that a secret is bound to its host and header and never in what the box gets, and MCP's
//! OAuth sign-in from discovery to tokens, with a made-up browser.

use std::cell::RefCell;
use std::io::{Read as _, Write as _};

use serde_json::{Value, json};

use super::net::{Ask, Reply, Web};
use super::store::{self, Plug, SignIn};
use super::{Wanted, made, words};
use crate::paths::with_state;

/// A made-up internet: answers as `answer` says, and keeps what it was asked.
struct Made<F: Fn(&Ask) -> Reply> {
    answer: F,
    asked: RefCell<Vec<Ask>>,
}

impl<F: Fn(&Ask) -> Reply> Web for Made<F> {
    fn send(&self, ask: &Ask) -> Result<Reply, String> {
        self.asked.borrow_mut().push(ask.clone());
        Ok((self.answer)(ask))
    }
}

fn web<F: Fn(&Ask) -> Reply>(answer: F) -> Made<F> {
    Made {
        answer,
        asked: RefCell::new(Vec::new()),
    }
}

/// An answer: status, content type, more headers, body.
fn reply(status: u16, kind: &str, more: &[(&str, &str)], body: &Value) -> Reply {
    let mut headers = vec![("Content-Type".to_string(), kind.to_string())];
    headers.extend(
        more.iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string())),
    );
    Reply {
        status,
        headers,
        body: body.to_string(),
    }
}

/// An MCP server's answer to `initialize`: open, as a stream.
fn open() -> Reply {
    reply(200, "text/event-stream", &[], &Value::Null)
}

fn wanted(name: &str, url: &str) -> Wanted {
    Wanted {
        name: name.into(),
        url: Some(url.into()),
        ..Wanted::default()
    }
}

/// The header `name` a request sent.
fn sent<'a>(ask: &'a Ask, name: &str) -> Option<&'a str> {
    ask.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn no_key(_: &str) -> anyhow::Result<String> {
    panic!("no key is asked for")
}

#[test]
fn a_server_with_no_sign_in_keeps_nothing_secret() {
    with_state(|_| {
        let net = web(|_| open());
        let (plug, secret) = made(
            &wanted("deepwiki", "https://mcp.deepwiki.com/mcp"),
            &net,
            &no_key,
            &|_| {},
        )
        .unwrap();
        assert_eq!(
            (
                plug.auth,
                plug.header.as_deref(),
                plug.placeholder.as_deref()
            ),
            (SignIn::None, None, None)
        );
        assert!(secret.is_none() && plug.mcp());
        let asked = net.asked.borrow();
        assert_eq!(asked.len(), 1);
        assert!(
            asked[0].body.contains("\"initialize\"") && sent(&asked[0], "authorization").is_none()
        );
    });
}

#[test]
fn a_key_is_checked_with_its_server_and_bound_to_its_host_and_header() {
    with_state(|_| {
        let net = web(|ask| match sent(ask, "x-api-key") {
            Some("real-exa-key") => open(),
            _ => reply(401, "application/json", &[], &json!({})),
        });
        let mut w = wanted("exa", "https://mcp.exa.example/mcp");
        w.header = Some("x-api-key".into());
        let typed = |_: &str| Ok("  real-exa-key\n".to_string());
        let (plug, secret) = made(&w, &net, &typed, &|_| {}).unwrap();
        let secret = secret.unwrap();
        let placeholder = plug.placeholder.clone().unwrap();
        assert_eq!(
            plug.header_line(),
            Some(("x-api-key".into(), placeholder.clone()))
        );
        assert_eq!(
            (secret.host.as_str(), secret.header.as_str()),
            ("mcp.exa.example", "x-api-key")
        );
        assert_eq!(
            (secret.key.as_deref(), secret.placeholder.as_str()),
            (Some("real-exa-key"), placeholder.as_str())
        );
        assert!(
            !serde_json::to_string(&plug)
                .unwrap()
                .contains("real-exa-key"),
            "the box never gets the key"
        );

        let wrong = |_: &str| Ok("wrong".to_string());
        let said = made(&w, &net, &wrong, &|_| {}).unwrap_err().to_string();
        assert!(said.contains("turned that key down"), "{said}");
        let none = |_: &str| Ok(" \n".to_string());
        assert!(
            made(&w, &net, &none, &|_| {})
                .unwrap_err()
                .to_string()
                .contains("No key typed")
        );
    });
}

#[test]
fn an_apis_key_goes_in_a_variable_as_a_placeholder() {
    with_state(|_| {
        let net = web(|_| panic!("an API's key isn't checked"));
        let mut w = wanted("openai", "https://api.openai.com");
        w.env = Some("OPENAI_API_KEY".into());
        let typed = |_: &str| Ok("sk-test-fake".to_string());
        let (plug, secret) = made(&w, &net, &typed, &|_| {}).unwrap();
        assert!(!plug.mcp() && plug.auth == SignIn::Key);
        assert_eq!(
            plug.header_line().unwrap().1,
            format!("Bearer {}", plug.placeholder.unwrap())
        );
        let secret = secret.unwrap();
        assert_eq!(
            (secret.host.as_str(), secret.header.as_str()),
            ("api.openai.com", "Authorization")
        );
    });
}

#[test]
fn an_address_that_isnt_an_mcp_server_says_what_to_do() {
    with_state(|_| {
        let net = web(|_| reply(404, "text/html", &[], &Value::Null));
        let said = made(&wanted("x", "https://example.com/"), &net, &no_key, &|_| {})
            .unwrap_err()
            .to_string();
        assert!(
            said.contains("HTTP 404") && said.contains("--env"),
            "{said}"
        );
    });
}

#[test]
fn hosts_the_gate_keys_itself_and_this_computer_are_not_connections() {
    with_state(|_| {
        let net = web(|_| open());
        for url in [
            "https://api.github.com/mcp",
            "https://api.githubcopilot.com/mcp/",
            "https://api.anthropic.com/v1",
            "https://openherd.ai/mcp",
            "https://localhost/mcp",
            "https://192.168.1.10/mcp",
            "http://mcp.example.com/mcp",
        ] {
            let mut w = wanted("x", url);
            w.key = true;
            assert!(made(&w, &net, &no_key, &|_| {}).is_err(), "{url}");
        }
        assert!(net.asked.borrow().is_empty());
    });
}

#[test]
fn signing_in_again_keeps_how_it_signed_in() {
    with_state(|_| {
        let before = Plug {
            name: "exa".into(),
            url: "https://mcp.exa.example/mcp".into(),
            auth: SignIn::Key,
            header: Some("x-api-key".into()),
            env: None,
            placeholder: Some("openherd-gate-exa-0000000000000000".into()),
        };
        store::keep(&before, None).unwrap();
        let net = web(|ask| {
            if sent(ask, "x-api-key") == Some("new-key") {
                open()
            } else {
                reply(401, "", &[], &Value::Null)
            }
        });
        let typed = |_: &str| Ok("new-key".to_string());
        let (plug, secret) = made(
            &Wanted {
                name: "exa".into(),
                ..Wanted::default()
            },
            &net,
            &typed,
            &|_| {},
        )
        .unwrap();
        assert_eq!(
            (plug.url.as_str(), plug.header.as_deref()),
            (before.url.as_str(), Some("x-api-key"))
        );
        assert_ne!(
            plug.placeholder, before.placeholder,
            "a new sign-in, a new placeholder"
        );
        assert_eq!(secret.unwrap().key.as_deref(), Some("new-key"));
        let said = made(
            &Wanted {
                name: "nope".into(),
                ..Wanted::default()
            },
            &net,
            &typed,
            &|_| {},
        )
        .unwrap_err();
        assert!(said.to_string().contains("openherd connect nope URL"));
    });
}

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
        let (plug, secret) = made(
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

#[test]
fn connections_are_kept_apart_from_their_secrets_and_forgotten_whole() {
    with_state(|dir| {
        let net = web(|_| open());
        let mut w = wanted("exa", "https://mcp.exa.example/mcp");
        w.key = true;
        let typed = |_: &str| Ok("real-key-123".to_string());
        let (plug, secret) = made(&w, &net, &typed, &|_| {}).unwrap();
        store::keep(&plug, secret.as_ref()).unwrap();
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(dir.join("keys").join("connection-exa.json"), "{}").unwrap();
        let (deep, _) = made(
            &wanted("deepwiki", "https://mcp.deepwiki.com/mcp"),
            &net,
            &no_key,
            &|_| {},
        )
        .unwrap();
        store::keep(&deep, None).unwrap();
        let boxed = store::plugs_json();
        assert!(
            boxed.contains("deepwiki") && boxed.contains("exa") && !boxed.contains("real-key-123")
        );
        let public = std::fs::read_to_string(dir.join("connections.json")).unwrap();
        assert!(!public.contains("real-key-123"));
        assert_eq!(store::secrets()["exa"].key.as_deref(), Some("real-key-123"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("secrets").join("connections.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(store::forget("exa").unwrap());
        assert!(!store::forget("exa").unwrap());
        assert!(
            store::secrets().is_empty() && !dir.join("keys").join("connection-exa.json").exists()
        );
        assert_eq!(store::plugs().keys().collect::<Vec<_>>(), ["deepwiki"]);
        let listed = words::listed(&store::plugs());
        assert!(
            listed.contains("deepwiki") && listed.contains("no sign-in"),
            "{listed}"
        );
    });
}
