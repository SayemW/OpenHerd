//! Codex's sign-in, and the box's copy of it with no key in it.

use serde_json::{Value, json};

use super::super::CodexFrom::{Login, Own};
use super::super::codex::{b64url, codex_expiry, dummy_codex_auth, jwt_claims};
use super::{no_programs, no_services, offline, put};
use crate::run::DUMMY;

const AUTH: &str = "https://api.openai.com/auth";

/// A sign-in shaped like Codex's, whose access token says `claims`.
fn sign_in(claims: &Value) -> String {
    let token = format!(
        "{}.{}.signature",
        b64url(&json!({"alg": "RS256"})),
        b64url(claims)
    );
    json!({"tokens": {"access_token": token, "refresh_token": "rt-real", "id_token": "x.y.z"}})
        .to_string()
}

#[test]
fn a_jwts_claims_read_with_or_without_padding() {
    let claims = json!({"exp": 1_900_000_000, "sub": "a?"});
    let part = b64url(&claims);
    assert!(!part.ends_with('='));
    assert_eq!(jwt_claims(&format!("h.{part}.s")), Some(claims.clone()));
    let padded = format!("{part}{}", "=".repeat((4 - part.len() % 4) % 4));
    assert_ne!(padded, part, "this one has padding");
    assert_eq!(jwt_claims(&format!("h.{padded}.s")), Some(claims));
    assert_eq!(jwt_claims("not-a-jwt"), None);
    assert_eq!(jwt_claims("h.!!!.s"), None);
}

#[test]
fn the_box_copy_of_codex_sign_in_holds_no_key_and_keeps_the_plan() {
    offline(no_programs(), no_services(), |dir| {
        let real = sign_in(&json!({"exp": 1_900_000_000, AUTH: {"chatgpt_plan_type": "pro"}}));
        put(dir, "home/.codex/auth.json", &real);
        let dummy = dummy_codex_auth();
        let text = dummy.to_string();
        assert!(!text.contains("rt-real") && !text.contains("signature"));
        assert_eq!(dummy["auth_mode"], "chatgpt");
        assert_eq!(dummy["OPENAI_API_KEY"], Value::Null);
        let tokens = &dummy["tokens"];
        assert_eq!(tokens["refresh_token"], DUMMY);
        assert_eq!(tokens["account_id"], "openherd-gate-account");
        let access = jwt_claims(tokens["access_token"].as_str().unwrap()).unwrap();
        assert_eq!(access[AUTH]["chatgpt_plan_type"], "pro");
        assert_eq!(access[AUTH]["chatgpt_account_id"], "openherd-gate-account");
        assert_eq!(access[AUTH]["user_id"], "user-openherd-gate");
        let iat = access["iat"].as_i64().unwrap();
        assert_eq!(access["exp"].as_i64().unwrap() - iat, 10 * 365 * 86_400);
        let id = jwt_claims(tokens["id_token"].as_str().unwrap()).unwrap();
        assert_eq!(id["email"], "agent@openherd.invalid");
        assert!(tokens["id_token"].as_str().unwrap().ends_with(".openherd"));
        let header = tokens["id_token"]
            .as_str()
            .unwrap()
            .split('.')
            .next()
            .unwrap();
        assert_eq!(header, b64url(&json!({"alg": "none", "typ": "JWT"})));
        let stamp = dummy["last_refresh"].as_str().unwrap();
        let shape = regex::Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$").unwrap();
        assert!(shape.is_match(stamp), "{stamp}");
    });
}

#[test]
fn with_no_codex_sign_in_the_plan_is_plus() {
    offline(no_programs(), no_services(), |dir| {
        let dummy = dummy_codex_auth();
        let access = jwt_claims(dummy["tokens"]["access_token"].as_str().unwrap()).unwrap();
        assert_eq!(access[AUTH]["chatgpt_plan_type"], "plus");
        put(
            dir,
            "home/.codex/auth.json",
            r#"{"tokens": {"access_token": "opaque"}}"#,
        );
        let dummy = dummy_codex_auth();
        let access = jwt_claims(dummy["tokens"]["access_token"].as_str().unwrap()).unwrap();
        assert_eq!(access[AUTH]["chatgpt_plan_type"], "plus");
    });
}

#[test]
fn codexs_sign_in_says_when_it_expires() {
    offline(no_programs(), no_services(), |dir| {
        assert_eq!(codex_expiry(), None, "no sign-in");
        put(
            dir,
            "secrets/codex_login.json",
            &sign_in(&json!({"exp": 1_900_000_000})),
        );
        assert_eq!(
            codex_expiry(),
            Some((1_900_000_000.0, Login)),
            "the one `login codex` made"
        );
        put(
            dir,
            "keys/codex_login.json",
            &sign_in(&json!({"exp": 1_950_000_000})),
        );
        assert_eq!(
            codex_expiry(),
            Some((1_950_000_000.0, Login)),
            "as the gate last refreshed it"
        );
        put(
            dir,
            "home/.codex/auth.json",
            r#"{"tokens": {"access_token": "opaque"}}"#,
        );
        assert_eq!(
            codex_expiry(),
            Some((0.0, Own)),
            "Codex's own comes first, unreadable"
        );
    });
}
