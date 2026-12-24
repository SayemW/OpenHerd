//! Claude Code's token, read from its sign-in's screen, and keys that are pasted: each checked
//! with a stand-in for its service.

use std::cell::RefCell;
use std::rc::Rc;

use super::super::claude::{COUNT_TOKENS, claude_login, keep_pasted, key_check, token_from_screen};
use super::super::net::{Ask, Body, FakeNet};
use super::{no_programs, offline, out_dir, said};
use crate::fail::said as shown;
use crate::paths::path;
use crate::run::{Fake, Out};
use crate::web::WebError;

const TOKEN: &str = "sk-ant-oat01-abcdefghij_KLMNOP-qrstuvwxyz0123456789";

/// Anthropic, as far as checking a key goes: only `TOKEN` works. Every key it was asked about is
/// kept in `asked`.
fn anthropic(asked: Rc<RefCell<Vec<String>>>) -> FakeNet {
    Box::new(move |ask: &Ask<'_>| {
        assert_eq!(ask.url, COUNT_TOKENS);
        assert!(matches!(ask.body, Body::Json(b) if b["model"] == "claude-haiku-4-5"));
        let auth = ask
            .headers
            .iter()
            .find(|(k, _)| *k == "Authorization")
            .unwrap()
            .1;
        assert!(
            ask.headers
                .contains(&("anthropic-beta", "oauth-2025-04-20"))
        );
        let key = auth.strip_prefix("Bearer ").unwrap().to_string();
        let works = key == TOKEN;
        asked.borrow_mut().push(key);
        if works {
            Ok(super::answer(&serde_json::json!({"input_tokens": 8})))
        } else {
            let body = r#"{"type":"error","error":{"type":"authentication_error","message":"Invalid bearer token"}}"#;
            Err(WebError::Status(401, body.into()))
        }
    })
}

/// A screen's recording where `claude setup-token` showed `TOKEN`, wrapped on two lines.
fn screen() -> String {
    let (first, rest) = TOKEN.split_at(30);
    format!(
        "\x1b[?25l\x1b]0;claude\x07Your OAuth token (valid for 1 year):\r\n\r\n\x1b[1m{first}\r\n\
         {rest}\x1b[0m\r\n\r\nStore this token securely. sk-ant-oops!\r\n"
    )
}

/// The link `claude setup-token` opens, which comes back to a port in its container.
const LINK: &str =
    "https://claude.com/oauth?redirect_uri=http%3A%2F%2Flocalhost%3A37077%2Fcallback";

/// Docker, where the sign-in container writes [`LINK`], and records `screen` (or nothing).
fn records(screen: Option<String>) -> Fake {
    Box::new(move |args, _| {
        if args.starts_with(&["docker", "run"])
            && let (Some(text), Some(out)) = (&screen, out_dir(args))
        {
            assert!(args.last().unwrap().contains("claude setup-token"));
            std::fs::write(out.join("screen"), text).unwrap();
        }
        Out {
            stdout: LINK.into(),
            ..Out::default()
        }
    })
}

#[test]
fn a_wrapped_token_is_read_whole_from_the_screen() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    offline(no_programs(), anthropic(asked.clone()), |dir| {
        let file = dir.join("screen");
        std::fs::write(&file, screen()).unwrap();
        assert_eq!(token_from_screen(&file).as_deref(), Some(TOKEN));
        assert_eq!(token_from_screen(&dir.join("none")), None);
    });
    let (first, _) = TOKEN.split_at(30);
    assert_eq!(*asked.borrow(), [first, TOKEN], "its first line, then both");
}

#[test]
fn claude_codes_sign_in_keeps_the_token_it_showed() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    offline(records(Some(screen())), anthropic(asked), |_| {
        super::super::keys::private_dirs().unwrap();
        claude_login().unwrap();
        let kept = std::fs::read_to_string(path(&["secrets", "claude_oauth_token"])).unwrap();
        assert_eq!(kept, TOKEN);
        assert_eq!(std::fs::read_dir(path(&["secrets"])).unwrap().count(), 1);
        assert_eq!(
            said().last().map(String::as_str),
            Some("Claude Code is signed in, for the gate only; the box never sees the token.")
        );
    });
}

#[test]
fn a_sign_in_with_no_token_that_works_keeps_nothing() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    offline(records(None), anthropic(asked), |_| {
        super::super::keys::private_dirs().unwrap();
        let e = claude_login().unwrap_err();
        assert!(
            shown(&e).starts_with("Claude Code isn't signed in"),
            "{}",
            shown(&e)
        );
        assert_eq!(std::fs::read_dir(path(&["secrets"])).unwrap().count(), 0);
    });
}

/// What `key_check` says when Anthropic answers `status` with `message`.
fn check_with(status: u16, message: &'static str) -> (Option<bool>, String) {
    let services: FakeNet = Box::new(move |_| {
        let body = format!(r#"{{"error":{{"message":"{message}"}}}}"#);
        Err(WebError::Status(status, body))
    });
    offline(no_programs(), services, |_| key_check("claude", "sk-ant-x"))
}

#[test]
fn only_a_token_anthropic_calls_invalid_is_refused() {
    let refused = (Some(false), "HTTP 401: Invalid bearer token".to_string());
    assert_eq!(check_with(401, "Invalid bearer token"), refused);
    assert_eq!(check_with(401, "Token expired").0, Some(false));
    assert_eq!(check_with(401, "OAuth token REVOKED").0, Some(false));
    assert_eq!(
        check_with(401, "x").0,
        Some(true),
        "a 401 for another reason"
    );
    assert_eq!(check_with(403, "not allowed").0, Some(true));
    assert_eq!(
        check_with(429, "slow down"),
        (None, "HTTP 429: slow down".into())
    );
    assert_eq!(check_with(529, "overloaded").0, None);
    let offline_check = offline(no_programs(), super::no_services(), |_| {
        key_check("claude", "sk-ant-x")
    });
    assert_eq!(offline_check, (None, "no network in tests".into()));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let works = offline(no_programs(), anthropic(asked), |_| {
        key_check("claude", TOKEN)
    });
    assert_eq!(works, (Some(true), String::new()));
}

#[test]
fn other_services_keys_arent_checked() {
    let services: FakeNet = Box::new(|ask| unreachable!("{}", ask.url));
    let got = offline(no_programs(), services, |_| key_check("opencode", "k"));
    assert_eq!(got, (None, String::new()));
}

#[test]
fn a_pasted_key_is_kept_unless_its_service_refuses_it() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    offline(no_programs(), anthropic(asked), |_| {
        assert_eq!(
            shown(&keep_pasted("opencode", "").unwrap_err()),
            "Nothing pasted."
        );
        keep_pasted("opencode", "zen-key").unwrap();
        let kept = std::fs::read_to_string(path(&["secrets", "opencode_api_key"])).unwrap();
        assert_eq!(kept, "zen-key");
        assert_eq!(
            said(),
            [
                "Saved, though it couldn't be checked (). It's for the gate only; the box never \
              sees it."
            ]
        );
        let e = keep_pasted("claude", "sk-ant-wrong").unwrap_err();
        assert_eq!(
            shown(&e),
            "Not saved: that key doesn't work (HTTP 401: Invalid bearer token). Try again: \
             openherd login claude"
        );
        assert!(!path(&["secrets", "claude_oauth_token"]).exists());
        keep_pasted("claude", TOKEN).unwrap();
        assert!(said().last().unwrap().starts_with("It works. "));
    });
}
