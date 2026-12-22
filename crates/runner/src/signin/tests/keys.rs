//! Where the sign-ins are kept, who's signed in, and what the box holds in their place.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Value, json};

use super::super::keys::{
    box_sign_ins, copy_again, gh_token, has_key, real_keys, save_keys, sign_in_message, signed_in,
};
use super::super::{AGY_LOGIN, CODEX_AUTH, COPILOT_TOKEN, GROK_LOGIN};
use super::{no_programs, no_services, offline, put};
use crate::agents::{Meta, save_meta};
use crate::paths::path;
use crate::run::{DUMMY, Fake, Out, said};

/// The GitHub CLI here, signed in with `token`; every other program does nothing.
fn gh_says(token: &'static str) -> Fake {
    Box::new(move |args, _| {
        if args.starts_with(&["gh", "auth", "token"]) {
            said(&format!("{token}\n"))
        } else {
            Out::default()
        }
    })
}

/// Copilot's key (the GitHub CLI's, which reaches private repositories) stays at the gate only
/// while an agent here runs Copilot: when the last one leaves, it goes. From
/// `runner/tests/listener_check.py`.
#[test]
fn copilots_key_goes_when_the_last_copilot_agent_leaves() {
    offline(gh_says("gh-key"), no_services(), |_| {
        let pilot = |name: &str| Meta {
            name: name.into(),
            project: "p".into(),
            agent: "copilot".into(),
            ..Meta::default()
        };
        save_meta(&pilot("pilot-one")).unwrap();
        save_meta(&pilot("pilot-two")).unwrap();
        save_keys(None).unwrap();
        let key = path(&["secrets", COPILOT_TOKEN]);
        assert_eq!(std::fs::read_to_string(&key).unwrap(), "gh-key");
        crate::leaving::forget(&pilot("pilot-one")).unwrap();
        assert!(key.exists(), "a Copilot agent is left: its key stays");
        crate::leaving::forget(&pilot("pilot-two")).unwrap();
        assert!(
            !key.exists(),
            "the last Copilot agent left: its key is gone"
        );
    });
}

#[test]
fn copilots_key_reaches_the_gate_for_a_new_copilot_agent_only() {
    offline(gh_says("gh-key"), no_services(), |_| {
        let codex = Meta {
            name: "c".into(),
            agent: "codex".into(),
            ..Meta::default()
        };
        save_keys(Some(&codex)).unwrap();
        assert!(!path(&["secrets", COPILOT_TOKEN]).exists());
        let copilot = Meta {
            agent: "copilot".into(),
            ..codex
        };
        save_keys(Some(&copilot)).unwrap();
        assert!(path(&["secrets", COPILOT_TOKEN]).exists());
    });
}

/// The GitHub CLI's key lasts 8 hours since its 2.108: the gate gets each newer one while a
/// Copilot agent is here, and keeps the last when the GitHub CLI gives none.
#[test]
fn the_gate_gets_the_github_clis_newer_key_while_a_copilot_agent_is_here() {
    let says = Rc::new(RefCell::new("first"));
    let gh = Rc::clone(&says);
    let fake: Fake = Box::new(move |_, _| said(*gh.borrow()));
    offline(fake, no_services(), |_| {
        let key = path(&["secrets", COPILOT_TOKEN]);
        copy_again().unwrap();
        assert!(!key.exists(), "no Copilot agent: no key at the gate");
        let pilot = Meta {
            name: "pilot".into(),
            project: "p".into(),
            agent: "copilot".into(),
            ..Meta::default()
        };
        save_meta(&pilot).unwrap();
        for (now, kept) in [("first", "first"), ("newer", "newer"), ("", "newer")] {
            *says.borrow_mut() = now;
            copy_again().unwrap();
            assert_eq!(std::fs::read_to_string(&key).unwrap(), kept);
        }
    });
}

/// The person's own Codex refreshes its sign-in as they use it: the gate gets that one.
#[test]
fn the_gate_gets_what_the_persons_codex_refreshed() {
    offline(no_programs(), no_services(), |dir| {
        let codex = Meta {
            name: "c".into(),
            project: "p".into(),
            agent: "codex".into(),
            ..Meta::default()
        };
        save_meta(&codex).unwrap();
        for token in ["a.b.c", "d.e.f"] {
            let auth = format!(r#"{{"tokens": {{"access_token": "{token}"}}}}"#);
            put(dir, "home/.codex/auth.json", &auth);
            copy_again().unwrap();
            let copy = path(&["secrets", CODEX_AUTH]);
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), auth);
        }
    });
}

#[test]
fn codexs_sign_in_is_copied_for_the_gate_readable_by_this_user_only() {
    offline(no_programs(), no_services(), |dir| {
        put(dir, "home/.codex/auth.json", r#"{"tokens": {}}"#);
        save_keys(None).unwrap();
        assert!(
            !path(&["secrets", CODEX_AUTH]).exists(),
            "no access token: no sign-in"
        );
        let auth = r#"{"tokens": {"access_token": "a.b.c"}}"#;
        put(dir, "home/.codex/auth.json", auth);
        save_keys(None).unwrap();
        let copy = path(&["secrets", CODEX_AUTH]);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), auth);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode();
            assert_eq!(mode(&copy) & 0o777, 0o600);
            assert_eq!(mode(&path(&["secrets"])) & 0o777, 0o700);
            assert_eq!(mode(&path(&["keys"])) & 0o777, 0o700);
        }
    });
}

/// The sign-in `openherd login codex` made isn't copied: the gate reads it where it is and
/// refreshes it, and a copy would come before (and be older than) what it refreshed. A copy of
/// another sign-in goes, so the gate reads this one.
#[test]
fn codexs_sign_in_from_openherd_login_is_left_where_the_gate_refreshes_it() {
    offline(no_programs(), no_services(), |dir| {
        let auth = r#"{"tokens": {"access_token": "a.b.c"}}"#;
        put(dir, "home/.codex/auth.json", auth);
        save_keys(None).unwrap();
        let copy = path(&["secrets", CODEX_AUTH]);
        assert!(copy.exists(), "their own Codex's: copied");
        std::fs::remove_file(dir.join("home/.codex/auth.json")).unwrap();
        put(dir, "secrets/codex_login.json", auth);
        save_keys(None).unwrap();
        assert!(!copy.exists(), "`openherd login codex`'s: not copied");
        assert!(signed_in("codex"));
    });
}

#[test]
fn each_cli_is_signed_in_once_its_sign_in_is_kept() {
    offline(no_programs(), no_services(), |dir| {
        let all = ["codex", "claude", "antigravity", "grok", "copilot"];
        assert!(all.iter().all(|a| !signed_in(a)), "nothing kept yet");
        assert!(
            signed_in("opencode"),
            "OpenCode's free models need no sign-in"
        );
        assert!(!signed_in("something-else"));
        put(
            dir,
            "secrets/codex_login.json",
            r#"{"tokens": {"access_token": "a"}}"#,
        );
        put(dir, "secrets/claude_oauth_token", "sk-ant-oat01-x");
        put(dir, &format!("secrets/{AGY_LOGIN}"), "{}");
        put(dir, &format!("secrets/{GROK_LOGIN}"), "{}");
        put(dir, "secrets/copilot_login", "gho_kept\n");
        assert!(all.iter().all(|a| signed_in(a)));
        assert_eq!(gh_token(), "gho_kept", "the one `login copilot` made");
        assert!(has_key("claude") && !has_key("opencode") && !has_key("codex"));
    });
}

#[test]
fn the_github_clis_own_sign_in_comes_first() {
    offline(gh_says("gho_cli"), no_services(), |dir| {
        put(dir, "secrets/copilot_login", "gho_kept");
        assert_eq!(gh_token(), "gho_cli");
    });
}

#[test]
fn each_cli_says_how_to_sign_it_in() {
    assert_eq!(
        sign_in_message("claude"),
        "The gate has no Claude sign-in yet: run `openherd login claude`."
    );
    assert_eq!(
        sign_in_message("grok"),
        "Grok Build isn't signed in: run `openherd login grok`."
    );
    assert_eq!(sign_in_message("opencode"), "");
}

#[test]
fn the_box_holds_placeholders_shaped_like_the_sign_ins() {
    offline(no_programs(), no_services(), |dir| {
        let token = json!({"token": {"access_token": DUMMY}}).to_string();
        let agy = json!({"refresh_token": "1//real-refresh-token", "client_id": "c",
            "box": {"antigravity-oauth-token": token, "../away": "x", "settings": "{}"}});
        put(dir, &format!("secrets/{AGY_LOGIN}"), &agy.to_string());
        let grok = json!({"key": "xai-real-key-0000", "box": {"n::c": {"key": DUMMY}}});
        put(dir, &format!("secrets/{GROK_LOGIN}"), &grok.to_string());
        let files = box_sign_ins().unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                ".codex/auth.json",
                ".gemini/antigravity-cli/antigravity-oauth-token",
                ".gemini/antigravity-cli/settings",
                ".grok/auth.json"
            ]
        );
        assert_eq!(files[1].1, token);
        let on_box: Value = serde_json::from_str(&files[3].1).unwrap();
        assert_eq!(on_box, json!({"n::c": {"key": DUMMY}}));
        let all: String = files.iter().map(|(_, t)| t.as_str()).collect();
        assert!(
            !all.contains("1//real") && !all.contains("xai-real"),
            "no real key in the box"
        );
    });
}

#[test]
fn with_no_sign_ins_the_box_still_gets_codexs_shape() {
    offline(no_programs(), no_services(), |_| {
        let files = box_sign_ins().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, ".codex/auth.json");
    });
}

#[test]
fn every_real_key_is_listed_to_check_the_box() {
    offline(gh_says("gho_cli_key_0000"), no_services(), |dir| {
        put(
            dir,
            "home/.codex/auth.json",
            r#"{"tokens": {"access_token": "codex-access-0000", "refresh_token": "short"}}"#,
        );
        put(
            dir,
            "secrets/github_login.json",
            r#"{"key": "github-key-00000", "refresh_token": "github-refresh-0"}"#,
        );
        put(dir, "secrets/opencode_api_key", "opencode-key-0000\n");
        put(
            dir,
            &format!("secrets/{GROK_LOGIN}"),
            r#"{"key": "xai-key-00000000", "refresh_token": "xai-refresh-0000"}"#,
        );
        put(
            dir,
            &format!("secrets/{AGY_LOGIN}"),
            r#"{"refresh_token": "1//google-0000"}"#,
        );
        put(
            dir,
            "secrets/connections.json",
            r#"{"exa": {"id": "a", "host": "mcp.exa.example", "header": "x-api-key",
                         "placeholder": "openherd-gate-exa-0000000000000000", "key": "exa-key-00000000"},
                "linear": {"id": "b", "host": "mcp.linear.example", "header": "Authorization",
                           "placeholder": "openherd-gate-linear-0000000000000000",
                           "oauth": {"token_url": "https://linear.example/token", "client_id": "app",
                                     "access_token": "linear-access-000", "refresh_token": "linear-refresh-00",
                                     "expires_at": 0}}}"#,
        );
        let mut real = real_keys();
        real.sort();
        assert_eq!(
            real,
            [
                "1//google-0000",
                "codex-access-0000",
                "exa-key-00000000",
                "gho_cli_key_0000",
                "github-key-00000",
                "github-refresh-0",
                "linear-access-000",
                "linear-refresh-00",
                "opencode-key-0000",
                "xai-key-00000000",
                "xai-refresh-0000"
            ]
        );
    });
}
