//! `openherd login github`, with OpenHerd's app: from `runner/tests/github_check.py`, its
//! section "the GitHub sign-in, with OpenHerd's app". GitHub's answers are made up here.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::{Value, json};

use super::super::github::{
    DEVICE_URL, GITHUB_APP, TOKEN_URL, USER_URL, extra_scopes, github_login, login_github,
};
use super::super::net::Reply;
use super::{form, no_programs, offline, opened, pauses, put, said};
use crate::fail::said as shown;
use crate::paths::{now, path};
use crate::web::WebError;

/// What one sign-in did.
struct Run {
    /// Why it stopped, if it did.
    problem: Option<String>,
    /// What the person was told.
    said: Vec<String>,
    /// What's kept for the gate after.
    kept: Option<Value>,
    /// Whether the gate's refreshed copy of an older sign-in is still there.
    old_copy: bool,
    /// How long it waited between looks.
    pauses: Vec<u64>,
    /// What it opened in a browser.
    opened: Vec<String>,
}

fn device(expires_in: u64) -> Value {
    json!({"device_code": "dc", "user_code": "ABCD-1234",
           "verification_uri": "https://github.com/login/device",
           "interval": 5, "expires_in": expires_in})
}

fn pending() -> Value {
    json!({"error": "authorization_pending"})
}

fn got() -> Value {
    json!({"access_token": "gho_made_up", "scope": "public_repo,workflow"})
}

/// A sign-in where GitHub says `scopes` of the key, and answers the looks with `polls`.
fn signs_in(scopes: &'static str, polls: Vec<Value>) -> Run {
    signs_in_with(device(900), scopes, polls)
}

fn signs_in_with(code: Value, scopes: &'static str, polls: Vec<Value>) -> Run {
    let polls = Rc::new(RefCell::new(VecDeque::from(polls)));
    let services = Box::new(move |ask: &super::super::net::Ask<'_>| {
        let fields = form(ask);
        let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(
            field("client_id").as_deref(),
            Some(GITHUB_APP),
            "{}",
            ask.url
        );
        match ask.url {
            DEVICE_URL => {
                assert_eq!(field("scope").as_deref(), Some("public_repo workflow"));
                Ok(super::answer(&code))
            }
            TOKEN_URL => {
                assert_eq!(field("device_code").as_deref(), Some("dc"));
                polls.borrow_mut().pop_front().map_or_else(
                    || Err(WebError::Net("asked too often".into())),
                    |v| Ok(super::answer(&v)),
                )
            }
            _ => unreachable!("{}", ask.url),
        }
    });
    let services = Box::new(move |ask: &super::super::net::Ask<'_>| {
        if ask.url != USER_URL {
            return services(ask);
        }
        assert_eq!(ask.headers, [("Authorization", "token gho_made_up")]);
        Ok(Reply {
            headers: vec![("X-OAuth-Scopes".into(), scopes.into())],
            body: json!({"login": "me"}).to_string(),
        })
    });
    offline(no_programs(), services, |dir| {
        put(
            dir,
            "keys/github_login.json",
            r#"{"key": "the gate's refreshed copy"}"#,
        );
        super::super::keys::private_dirs().unwrap();
        let problem = login_github().err().map(|e| shown(&e));
        Run {
            problem,
            said: said(),
            kept: github_login(),
            old_copy: path(&["keys", "github_login.json"]).exists(),
            pauses: pauses(),
            opened: opened(),
        }
    })
}

#[test]
fn the_person_enters_githubs_code_and_the_key_is_kept_for_the_gate() {
    let run = signs_in(
        "public_repo, workflow",
        vec![
            pending(),
            json!({"error": "slow_down", "interval": 10}),
            got(),
        ],
    );
    assert_eq!(run.problem, None);
    assert!(run.said.iter().any(|s| s.contains("ABCD-1234")));
    assert_eq!(
        run.kept,
        Some(json!({"key": "gho_made_up", "login": "me", "client_id": GITHUB_APP}))
    );
    assert!(!run.old_copy, "the gate's copy of the old sign-in is gone");
    assert_eq!(run.pauses, [5, 5, 10], "GitHub's slow_down is heeded");
    assert_eq!(run.opened, ["https://github.com/login/device"]);
    assert_eq!(
        run.said.last().map(String::as_str),
        Some("GitHub is signed in as me, for public repositories. The gate keeps the key.")
    );
}

#[test]
fn a_key_that_reaches_private_repositories_is_refused_never_kept() {
    let run = signs_in("public_repo, repo", vec![got()]);
    assert!(run.problem.is_some());
    assert_eq!(run.kept, None);
    assert!(run.old_copy, "nothing changed at the gate");
}

#[test]
fn a_key_that_can_do_more_than_public_repositories_is_refused_never_kept() {
    let run = signs_in("public_repo, delete_repo, admin:repo_hook", vec![got()]);
    assert_eq!(
        run.problem.as_deref(),
        Some(
            "That GitHub key can do more than public repositories (admin:repo_hook, \
             delete_repo), so the gate won't keep it. Revoke OpenHerd at \
             https://github.com/settings/applications and sign in again."
        )
    );
    assert_eq!(run.kept, None);
}

#[test]
fn a_key_with_no_scopes_listed_a_github_apps_is_kept() {
    let run = signs_in("", vec![got()]);
    assert_eq!(run.problem, None);
    assert_eq!(
        run.kept.as_ref().and_then(|k| k.get("key")),
        Some(&json!("gho_made_up"))
    );
}

#[test]
fn a_sign_in_the_person_cancels_saves_nothing() {
    let run = signs_in("public_repo", vec![json!({"error": "access_denied"})]);
    assert_eq!(
        run.problem.as_deref(),
        Some("GitHub didn't sign you in (access_denied). Try again: openherd login github")
    );
    assert_eq!(run.kept, None);
}

#[test]
fn an_expiring_key_is_kept_with_what_refreshes_it() {
    let expiring = json!({"access_token": "gho_made_up", "refresh_token": "refresh-1",
                          "expires_in": 28800});
    let before = now();
    let run = signs_in("public_repo", vec![expiring]);
    let kept = run.kept.unwrap();
    assert_eq!(kept["refresh_token"], "refresh-1");
    let at = kept["expires_at"].as_f64().unwrap();
    assert!(at >= before + 28_800.0 && at < now() + 28_801.0);
}

#[test]
fn a_code_that_expires_says_so() {
    let run = signs_in_with(device(0), "public_repo", vec![]);
    assert_eq!(
        run.problem.as_deref(),
        Some("The code expired. Try again: openherd login github")
    );
    assert_eq!(run.kept, None);
}

#[test]
fn scopes_beyond_public_repositories_are_named_in_order() {
    assert_eq!(extra_scopes(""), Vec::<String>::new());
    assert_eq!(extra_scopes("public_repo"), Vec::<String>::new());
    assert_eq!(extra_scopes("public_repo, workflow"), Vec::<String>::new());
    assert_eq!(extra_scopes(" repo ,public_repo,gist"), ["gist", "repo"]);
}
