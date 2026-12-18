//! Codex's `ChatGPT` sign-in at the gate: the one `openherd login codex` made is refreshed as Codex
//! refreshes it (near its end, or once `ChatGPT` turned it down), and the gate keeps the refresh
//! token each refresh gives; a copy of the person's own Codex sign-in is never refreshed. Every
//! token here is made up, and `ChatGPT`'s token endpoint is too.

use std::path::Path;

use base64::Engine as _;
use http::StatusCode;
use serde_json::{Value, json};

use super::proxy::{Rig, get};
use super::{Fixture, call};
use crate::gate::rules::{Req, Verdict};
use crate::paths::now;
use crate::signin::{CODEX_AUTH, CODEX_LOGIN};

/// Where `ChatGPT`'s sign-ins are refreshed.
pub(super) const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";

/// A made-up access token that ends at `exp`, signed `sig`.
fn token(exp: f64, sig: &str) -> String {
    let part = |v: &Value| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string().as_bytes())
    };
    let claims = json!({"exp": exp, "iat": now()});
    format!("{}.{}.{sig}", part(&json!({"alg": "none"})), part(&claims))
}

/// The made-up token endpoint: new tokens for a refresh token it knows (each refresh gives a new
/// refresh token), none for a revoked one.
pub(super) fn refreshed(body: &Value) -> Result<Value, String> {
    let n = match body["refresh_token"].as_str() {
        Some("codex-refresh-revoked") => return Err("invalid_grant".into()),
        Some("codex-refresh-1") => 2,
        _ => 3,
    };
    Ok(json!({
        "access_token": token(now() + 3600.0, &format!("codex-{n}")),
        "id_token": format!("x.y.codex-id-{n}"),
        "refresh_token": format!("codex-refresh-{n}"),
    }))
}

/// Writes a Codex sign-in as Codex keeps it, to `file` in the gate's `secrets/`: an access token
/// that ends at `exp`, this refresh token, got long ago.
fn sign_in(fx: &Fixture, file: &str, exp: f64, refresh: &str) {
    let auth = json!({
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": "x.y.codex-id-1",
            "access_token": token(exp, "codex-1"),
            "refresh_token": refresh,
            "account_id": "acct-made-up",
        },
        "last_refresh": "2026-01-02T03:04:05.123456Z",
    });
    std::fs::write(fx.gate.secrets.join(file), auth.to_string()).unwrap();
}

/// A JSON file.
fn read(file: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// A Codex model call, decided: the verdict, the request as it goes on, and what the gate sent
/// `ChatGPT`'s token endpoint for it, if it refreshed.
fn codex_call(fx: &Fixture) -> (Verdict, Req, Option<Value>) {
    let before = fx.asked.lock().unwrap().len();
    let url = "https://chatgpt.com/backend-api/codex/responses";
    let (verdict, req) = fx.decide(&call("POST", url).json(&json!({"input": "hi"})));
    let asked = fx.asked.lock().unwrap()[before..]
        .iter()
        .find(|(u, _)| u == TOKEN_URL)
        .map(|(_, sent)| serde_json::from_str(sent.as_deref().unwrap()).unwrap());
    (verdict, req, asked)
}

#[test]
fn an_expired_codex_login_is_refreshed_and_its_new_refresh_token_kept() {
    let fx = Fixture::new();
    sign_in(&fx, CODEX_LOGIN, now() - 10.0, "codex-refresh-1");
    let (verdict, req, asked) = codex_call(&fx);
    assert_eq!(verdict, Verdict::Allow("Codex model call".into()));
    let auth = req.header("authorization").unwrap();
    assert!(auth.ends_with(".codex-2"), "the refreshed one: {auth}");
    let codex_asks = json!({"client_id": "app_EMoamEEZ73f0CkXaXp7hrann",
        "grant_type": "refresh_token", "refresh_token": "codex-refresh-1"});
    assert_eq!(asked, Some(codex_asks), "as Codex asks");
    assert_eq!(
        req.connection.as_deref(),
        Some(CODEX_LOGIN),
        "a 401 refreshes it"
    );

    // The new refresh token is kept at the gate; the old one is spent.
    let file = fx.dir.join("keys").join(CODEX_LOGIN);
    let kept = read(&file);
    assert_eq!(kept["tokens"]["refresh_token"], "codex-refresh-2");
    assert_eq!(kept["tokens"]["id_token"], "x.y.codex-id-2");
    assert_eq!(kept["tokens"]["account_id"], "acct-made-up");
    assert_eq!(
        Some(kept["tokens"]["access_token"].as_str().unwrap()),
        auth.strip_prefix("Bearer ")
    );
    let theirs = read(&fx.gate.secrets.join(CODEX_LOGIN));
    assert_eq!(theirs["tokens"]["refresh_token"], "codex-refresh-1");

    // Fresh now: the next call goes with it, refreshing nothing.
    let (_, again, asked) = codex_call(&fx);
    assert_eq!(again.header("authorization").as_deref(), Some(&*auth));
    assert_eq!(asked, None);
}

#[test]
fn a_codex_login_chatgpt_turned_down_is_refreshed_with_the_newest_refresh_token() {
    let fx = Fixture::new();
    // Good for an hour by its own word.
    sign_in(&fx, CODEX_LOGIN, now() + 3600.0, "codex-refresh-1");
    let (_, req, asked) = codex_call(&fx);
    assert!(req.header("authorization").unwrap().ends_with(".codex-1"));
    assert_eq!(asked, None, "not near its end");
    fx.gate.turned_down(CODEX_LOGIN);
    let (_, req, asked) = codex_call(&fx);
    assert!(req.header("authorization").unwrap().ends_with(".codex-2"));
    assert_eq!(asked.unwrap()["refresh_token"], "codex-refresh-1");
    // Turned down just after the gate got it: it waits.
    fx.gate.turned_down(CODEX_LOGIN);
    assert_eq!(codex_call(&fx).2, None);
    // Turned down later than that: refreshed with the refresh token the last refresh gave.
    let file = fx.dir.join("keys").join(CODEX_LOGIN);
    let mut kept = read(&file);
    kept["last_refresh"] = json!("2026-01-02T03:04:05Z");
    std::fs::write(&file, kept.to_string()).unwrap();
    let (_, req, asked) = codex_call(&fx);
    assert_eq!(asked.unwrap()["refresh_token"], "codex-refresh-2");
    assert!(req.header("authorization").unwrap().ends_with(".codex-3"));
    assert_eq!(read(&file)["tokens"]["refresh_token"], "codex-refresh-3");
}

#[test]
fn a_codex_login_that_cant_be_refreshed_is_refused_saying_how_to_sign_in_again() {
    let fx = Fixture::new();
    sign_in(&fx, CODEX_LOGIN, now() - 10.0, "codex-refresh-revoked");
    let (verdict, _, asked) = codex_call(&fx);
    let Verdict::Refuse(why) = verdict else {
        panic!("refused, but {verdict:?}");
    };
    assert!(
        why.contains("didn't refresh") && why.contains("`openherd login codex`"),
        "{why}"
    );
    assert!(asked.is_some(), "the gate tried to refresh it");
    // It doesn't ask again at once, and still refuses.
    let (verdict, _, asked) = codex_call(&fx);
    assert!(matches!(verdict, Verdict::Refuse(_)) && asked.is_none());
    assert!(!fx.dir.join("keys").join(CODEX_LOGIN).exists());
}

#[test]
fn the_persons_own_codex_sign_in_is_never_refreshed() {
    let fx = Fixture::new();
    // A copy of their own Codex's, run out, beside one `openherd login codex` made: theirs goes.
    sign_in(&fx, CODEX_AUTH, now() - 10.0, "their-own-refresh");
    sign_in(&fx, CODEX_LOGIN, now() - 10.0, "codex-refresh-1");
    let theirs = read(&fx.gate.secrets.join(CODEX_AUTH))["tokens"]["access_token"].clone();
    assert!(!fx.gate.refreshes_codex() && !fx.gate.signs_in("chatgpt.com"));
    fx.gate.turned_down(CODEX_LOGIN);
    for _ in 0..2 {
        let (verdict, req, asked) = codex_call(&fx);
        assert_eq!(verdict, Verdict::Allow("Codex model call".into()));
        // As it is: ChatGPT judges it, and their Codex refreshes it.
        let sent = req.header("authorization").unwrap();
        assert_eq!(
            Some(sent.as_str()),
            theirs.as_str().map(|t| format!("Bearer {t}")).as_deref()
        );
        assert_eq!((asked, req.connection), (None, None));
    }
    assert!(fx.asked.lock().unwrap().iter().all(|(u, _)| u != TOKEN_URL));
    assert!(!fx.dir.join("keys").join(CODEX_LOGIN).exists());
}

#[tokio::test]
async fn a_codex_call_chatgpt_turns_down_goes_again_with_a_refreshed_sign_in() {
    let rig = Rig::new(true).await;
    // Good for an hour by its own word, but ChatGPT takes only the one the gate refreshes.
    sign_in(&rig.fx, CODEX_LOGIN, now() + 3600.0, "codex-refresh-1");
    let url = format!(
        "https://chatgpt.com:{}/backend-api/codex/models",
        rig.up.tls_port
    );
    let (status, body) = rig.https("chatgpt.com", get("GET", &url, b"")).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let auths: Vec<String> = rig
        .up
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.headers["authorization"].to_str().unwrap().to_string())
        .collect();
    assert_eq!(auths.len(), 2, "sent again, once: {auths:?}");
    assert!(auths[0].ends_with(".codex-1") && auths[1].ends_with(".codex-2"));
    let kept = read(&rig.fx.dir.join("keys").join(CODEX_LOGIN));
    assert_eq!(kept["tokens"]["refresh_token"], "codex-refresh-2");
}
