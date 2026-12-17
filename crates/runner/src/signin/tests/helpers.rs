//! The helpers in Antigravity's and Grok Build's sign-in containers (`AGY_KEEP` and `GROK_KEEP`
//! in the Python runner), on made-up sign-ins in a made-up home.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};

use super::super::agy::{self, GOOGLE_TOKEN, client_of};
use super::super::grok::{self, expiry, keep_from};
use super::super::net::{Ask, FakeNet};
use super::{form, no_programs, no_services, offline, put, said};
use crate::run::DUMMY;
use crate::web::WebError;

// Made-up clients and secrets, put together when the tests run: written out whole, they read as
// real ones to secret scanners.
/// A Google client, as Antigravity's program holds one.
fn client(number: &str, id: &str) -> String {
    format!("{number}-{id}.apps.{}", "googleusercontent.com")
}
fn old_client() -> String {
    client("1071006060591", "abcdefghijklmnopqrstuvwxyz012345")
}
fn new_client() -> String {
    client("884354919052", "0123456789abcdefghijklmnopqrstuv")
}
/// A Google client secret, all one letter.
fn secret(letter: &str) -> String {
    format!("{}-{}", "GOCSPX", letter.repeat(28))
}
fn stale() -> String {
    secret("A")
}
fn good() -> String {
    secret("B")
}

/// Antigravity's program, with its clients and secrets written in it among other bytes.
fn program(dir: &Path) -> std::path::PathBuf {
    let file = dir.join("agy");
    let mut bytes = b"\x00\x7fELF ".to_vec();
    for part in [old_client(), new_client(), good(), stale(), good()] {
        bytes.extend_from_slice(part.as_bytes());
        bytes.extend_from_slice(b"\x00\xff");
    }
    std::fs::write(&file, bytes).unwrap();
    file
}

/// Google, where only `good()` refreshes the sign-in. Every secret tried is kept in `tried`.
fn google(tried: Rc<RefCell<Vec<String>>>) -> FakeNet {
    Box::new(move |ask: &Ask<'_>| {
        assert_eq!(ask.url, GOOGLE_TOKEN);
        let fields = form(ask);
        let field = |k: &str| fields.iter().find(|(n, _)| n == k).unwrap().1.clone();
        assert_eq!(field("grant_type"), "refresh_token");
        assert_eq!(field("refresh_token"), "1//real-refresh");
        let secret = field("client_secret");
        tried.borrow_mut().push(secret.clone());
        if secret == good() {
            Ok(super::answer(&json!({"access_token": "ya29.new"})))
        } else {
            Err(WebError::Status(
                401,
                r#"{"error": "invalid_client"}"#.into(),
            ))
        }
    })
}

/// A home where Antigravity signed in (`unified`: with its newer sign-in).
fn signed_in(dir: &Path, unified: bool) -> std::path::PathBuf {
    let home = dir.join("home");
    let saved = json!({"token": {"access_token": "ya29.real-access", "refresh_token": "1//real-refresh",
        "id_token": "real-id", "token_type": "Bearer", "expiry": "2026-01-01T00:00:00Z"},
        "unified": unified, "id_token": "real-id", "id_token_email": "me@example.com"});
    let folder = ".gemini/antigravity-cli";
    put(
        &home,
        &format!("{folder}/antigravity-oauth-token"),
        &saved.to_string(),
    );
    put(
        &home,
        &format!("{folder}/antigravity-oauth-token-session"),
        "session 7",
    );
    put(
        &home,
        &format!("{folder}/antigravity-oauth-token-cache"),
        "ya29.cached",
    );
    put(&home, &format!("{folder}/settings.json"), "{}");
    std::fs::create_dir_all(home.join("out")).unwrap();
    home
}

fn kept(home: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(home.join("out/login.json")).unwrap()).unwrap()
}

#[test]
fn antigravitys_sign_in_is_kept_with_the_client_that_refreshes_it() {
    let tried = Rc::new(RefCell::new(Vec::new()));
    offline(no_programs(), google(tried.clone()), |dir| {
        let home = signed_in(dir, false);
        agy::keep(&home, &program(dir)).unwrap();
        let got = kept(&home);
        assert_eq!(got["refresh_token"], "1//real-refresh");
        assert_eq!(got["client_id"], old_client());
        assert_eq!(got["client_secret"], good());
        let on_box = got["box"].as_object().unwrap();
        let names: Vec<&str> = on_box.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            ["antigravity-oauth-token", "antigravity-oauth-token-session"]
        );
        assert_eq!(on_box["antigravity-oauth-token-session"], "session 7");
        let text = on_box["antigravity-oauth-token"].as_str().unwrap();
        for real in ["ya29.real", "1//real", "real-id", "me@example.com"] {
            assert!(
                !text.contains(real),
                "no key of the person's in the box: {text}"
            );
        }
        let boxed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(boxed["token"]["access_token"], DUMMY);
        assert_eq!(boxed["token"]["refresh_token"], DUMMY);
        assert_eq!(boxed["token"]["expiry"], "2036-01-01T00:00:00Z");
        assert_eq!(boxed["token"]["token_type"], "Bearer");
        assert!(boxed.get("id_token").is_none() && boxed["token"].get("id_token").is_none());
        assert_eq!(boxed["id_token_email"], "agent@openherd.invalid");
        assert!(said().is_empty());
    });
    assert_eq!(
        *tried.borrow(),
        [stale(), good()],
        "each secret, in order, until one works"
    );
}

#[test]
fn the_unified_sign_in_has_its_own_client() {
    let program = format!("x{} {}", old_client(), new_client());
    assert_eq!(client_of(program.as_bytes(), true), new_client());
    assert_eq!(client_of(program.as_bytes(), false), old_client());
    assert_eq!(
        client_of(format!("9{}", old_client()).as_bytes(), false),
        "",
        "not its id"
    );
    assert_eq!(client_of(b"nothing here", true), "");
}

#[test]
fn with_no_client_the_sign_in_is_kept_anyway() {
    offline(no_programs(), no_services(), |dir| {
        let home = signed_in(dir, true);
        std::fs::write(dir.join("agy"), format!("{} {}", old_client(), good())).unwrap();
        agy::keep(&home, &dir.join("agy")).unwrap();
        let got = kept(&home);
        assert_eq!(
            (got["client_id"].as_str(), got["client_secret"].as_str()),
            (Some(""), Some(""))
        );
        assert_eq!(got["refresh_token"], "1//real-refresh");
        assert_eq!(
            said(),
            [
                "Antigravity is signed in, but its client wasn't found; the gate can't refresh it yet."
            ]
        );
    });
}

#[test]
fn grok_builds_sign_in_is_kept_with_a_placeholder_copy_for_the_box() {
    let text = r#"{"https://auth.x.ai::client-abc": {"key": "xai-real", "refresh_token": "rt-real",
        "expires_at": 1767225600000, "email": "me@example.com", "first_name": "Sam", "plan": "x"},
        "a-second::account": {"key": "xai-other"}}"#;
    let got = keep_from(text).unwrap();
    assert_eq!(got["key"], "xai-real");
    assert_eq!(got["refresh_token"], "rt-real");
    assert_eq!(
        got["expires_at"],
        json!(1_767_225_600.0),
        "milliseconds, as seconds"
    );
    assert_eq!(got["issuer"], "https://auth.x.ai");
    assert_eq!(
        got["client_id"], "client-abc",
        "the first account, as written"
    );
    let boxed = &got["box"]["https://auth.x.ai::client-abc"];
    assert_eq!(got["box"].as_object().unwrap().len(), 1);
    assert_eq!(boxed["key"], DUMMY);
    assert_eq!(boxed["refresh_token"], DUMMY);
    assert_eq!(
        boxed["expires_at"],
        json!(1_767_225_600_000_i64 + 315_360_000_000)
    );
    assert_eq!(boxed["email"], "agent@openherd.invalid");
    assert_eq!(
        (boxed["first_name"].as_str(), boxed["last_name"].as_str()),
        (Some("OpenHerd"), Some("agent"))
    );
    assert_eq!(boxed["profile_image_asset_id"], Value::Null);
    assert_eq!(boxed["plan"], "x");
}

#[test]
fn grok_builds_own_issuer_and_client_are_kept() {
    let text =
        r#"{"n::c": {"key": "k", "oidc_issuer": "https://other.x.ai", "oidc_client_id": "own"}}"#;
    let got = keep_from(text).unwrap();
    assert_eq!(
        (got["issuer"].as_str(), got["client_id"].as_str()),
        (Some("https://other.x.ai"), Some("own"))
    );
    assert_eq!(got["refresh_token"], Value::Null);
    assert!(keep_from("{}").is_err() && keep_from(r#"{"n": {"no": "key"}}"#).is_err());
}

#[test]
fn grok_builds_expiry_reads_as_it_was_written() {
    let date = json!("2026-01-01T00:00:00Z");
    assert_eq!(
        expiry(Some(&date)).unwrap(),
        (json!(1_767_225_600.0), json!("2036-01-01T00:00:00Z"))
    );
    let fraction = json!("2026-01-01T00:00:00.5+00:00");
    assert_eq!(expiry(Some(&fraction)).unwrap().0, json!(1_767_225_600.5));
    let seconds = json!(1_767_225_600);
    assert_eq!(
        expiry(Some(&seconds)).unwrap(),
        (json!(1_767_225_600.0), json!(1_767_225_600 + 315_360_000))
    );
    let float = json!(1_767_225_600.5);
    assert_eq!(
        expiry(Some(&float)).unwrap(),
        (json!(1_767_225_600.5), json!(2_082_585_600.5))
    );
    assert_eq!(expiry(None).unwrap(), (json!(0.0), json!(315_360_000)));
    assert!(expiry(Some(&json!("soon"))).is_err());
}

#[test]
fn grok_builds_helper_writes_what_it_keeps() {
    offline(no_programs(), no_services(), |dir| {
        let home = dir.join("home");
        put(
            &home,
            ".grok/auth.json",
            r#"{"a::b": {"key": "xai-real", "expires_at": 5}}"#,
        );
        std::fs::create_dir_all(home.join("out")).unwrap();
        grok::keep(&home).unwrap();
        let got = kept(&home);
        assert_eq!(
            (got["key"].as_str(), got["client_id"].as_str()),
            (Some("xai-real"), Some("b"))
        );
        assert!(!got["box"].to_string().contains("xai-real"));
    });
}
