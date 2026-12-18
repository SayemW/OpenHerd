//! `openherd connect` against made-up services: how each kind of connection is found out and
//! kept, that a secret is bound to its host and header and never in what the box gets, and MCP's
//! OAuth sign-in from discovery to tokens, with a made-up browser.

use std::cell::RefCell;

use serde_json::{Value, json};

use super::net::{Ask, Reply, Web};
use super::store::{self, Plug, SignIn};
use super::{Got, Wanted, made, words};
use crate::paths::with_state;

mod oauth;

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
        let Got { plug, secret, .. } = made(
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
        let Got {
            plug,
            secret,
            unchecked,
        } = made(&w, &net, &typed, &|_| {}).unwrap();
        assert!(!unchecked, "it turned away a request with no key");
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
fn a_key_a_server_takes_without_checking_is_said_to_be_unchecked() {
    with_state(|_| {
        // Like Exa: it answers initialize with any key, or none.
        let net = web(|_| open());
        let mut w = wanted("exa", "https://mcp.exa.example/mcp");
        w.key = true;
        let typed = |_: &str| Ok("any-key".to_string());
        let got = made(&w, &net, &typed, &|_| {}).unwrap();
        assert!(got.unchecked);
        let said = words::connected(&got);
        assert!(said.contains("exa didn't check the key yet"), "{said}");
        let asked = net.asked.borrow();
        assert_eq!(asked.len(), 2, "once with the key, once without");
        assert!(sent(&asked[1], "authorization").is_none());
    });
}

#[test]
fn an_apis_key_goes_in_a_variable_as_a_placeholder() {
    with_state(|_| {
        let net = web(|_| panic!("an API's key isn't checked"));
        let mut w = wanted("openai", "https://api.openai.com");
        w.env = Some("OPENAI_API_KEY".into());
        let typed = |_: &str| Ok("sk-test-fake".to_string());
        let Got { plug, secret, .. } = made(&w, &net, &typed, &|_| {}).unwrap();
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
        let Got { plug, secret, .. } = made(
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

#[test]
fn connections_are_kept_apart_from_their_secrets_and_forgotten_whole() {
    with_state(|dir| {
        let net = web(|_| open());
        let mut w = wanted("exa", "https://mcp.exa.example/mcp");
        w.key = true;
        let typed = |_: &str| Ok("real-key-123".to_string());
        let Got { plug, secret, .. } = made(&w, &net, &typed, &|_| {}).unwrap();
        store::keep(&plug, secret.as_ref()).unwrap();
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(dir.join("keys").join("connection-exa.json"), "{}").unwrap();
        let Got { plug: deep, .. } = made(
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
        assert_eq!(
            store::forget("exa").unwrap().map(|p| p.name),
            Some("exa".into())
        );
        assert!(store::forget("exa").unwrap().is_none());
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

/// What `connect` and `disconnect` say of the agents that run: which were reopened, which wait to
/// be idle, which couldn't be; and when the box didn't take the change, or had it already.
#[test]
fn the_agents_that_run_are_said_to_be_reopened_or_to_wait() {
    use crate::listen::Reopened;
    use crate::sandbox::Plugged;
    let r = Reopened {
        now: vec!["a".into(), "b".into()],
        later: vec!["c".into()],
        failed: vec![("d".into(), "no server running".into())],
    };
    let said = words::boxed(&Plugged::Done, Some(&r), "gets it");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 3, "{said}");
    assert!(lines[0].ends_with(": a, b.") && lines[1].ends_with(": c."));
    assert!(lines[2].starts_with("d wasn't reopened (no server running)"));
    let none = words::boxed(&Plugged::Done, Some(&Reopened::default()), "loses it");
    assert_eq!(none, "No agent is running: each loses it when it starts.");
    let had = words::boxed(&Plugged::Done, None, "gets it");
    assert!(had.contains("had it already"));
    let down = words::boxed(&Plugged::NoBox, Some(&r), "loses it");
    assert_eq!(
        down,
        "The box isn't running: each agent loses it when it starts."
    );
}
