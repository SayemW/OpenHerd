//! Codex's `ChatGPT` sign-in: the person's (Codex's own on this computer, or the one
//! `openherd login codex` made), and the box's, shaped like it with no key in it.

use std::path::PathBuf;

use base64::Engine as _;
use base64::alphabet::URL_SAFE;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use super::{CODEX_LOGIN, person_home, read_json, truthy};
use crate::paths::path;
use crate::run::DUMMY;

/// The claim where `ChatGPT`'s sign-in keeps the account and its plan.
const AUTH: &str = "https://api.openai.com/auth";

/// URL-safe base64 that takes a part with or without its padding, as Python's decoder does once
/// the padding is added back.
const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// `data` as JSON in URL-safe base64, without padding: a part of a JWT.
pub(super) fn b64url(data: &Value) -> String {
    URL_SAFE_NO_PAD.encode(data.to_string())
}

/// The claims of a JWT, unchecked: None when it isn't one.
pub(super) fn jwt_claims(token: &str) -> Option<Value> {
    let part = token.split('.').nth(1)?;
    serde_json::from_slice(&LENIENT.decode(part).ok()?).ok()
}

/// Codex's sign-in on this computer, or the one `openherd login codex` made: the first that
/// holds an access token.
pub(super) fn codex_auth_file() -> Option<PathBuf> {
    [
        person_home().join(".codex").join("auth.json"),
        path(&["secrets", CODEX_LOGIN]),
    ]
    .into_iter()
    .find(|f| {
        read_json(f).is_some_and(|v| truthy(v.get("tokens").and_then(|t| t.get("access_token"))))
    })
}

/// Codex's sign-in, if the person has one.
pub(super) fn codex_auth() -> Option<Value> {
    read_json(&codex_auth_file()?)
}

/// Where Codex's sign-in comes from, which says who refreshes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodexFrom {
    /// The person's own Codex on this computer, which refreshes it as it's used.
    Own,
    /// `openherd login codex`: the gate refreshes it.
    Login,
}

/// When Codex's sign-in expires, in seconds since 1970 (0 when it can't be read), and where it
/// comes from; None when there's no sign-in. The one `openherd login codex` made is read as the
/// gate last refreshed it. For `doctor`.
pub(crate) fn codex_expiry() -> Option<(f64, CodexFrom)> {
    let file = codex_auth_file()?;
    let (auth, from) = if file == path(&["secrets", CODEX_LOGIN]) {
        let refreshed = read_json(&path(&["keys", CODEX_LOGIN]));
        let auth = refreshed.filter(|a| access_token(a).is_some());
        (auth.or_else(|| read_json(&file))?, CodexFrom::Login)
    } else {
        (read_json(&file)?, CodexFrom::Own)
    };
    let exp = access_token(&auth)
        .and_then(jwt_claims)
        .and_then(|c| c.get("exp").and_then(Value::as_f64));
    Some((exp.unwrap_or(0.0), from))
}

/// A sign-in's access token.
fn access_token(auth: &Value) -> Option<&str> {
    auth.get("tokens")?.get("access_token")?.as_str()
}

/// A sign-in shaped like Codex's with no key in it: Codex reads its claims, the gate swaps in the
/// real one. Account ids are placeholders too; the gate swaps them both ways.
pub(super) fn dummy_codex_auth() -> Value {
    let now = time::OffsetDateTime::now_utc();
    let iat = now.unix_timestamp();
    let later = iat + 10 * 365 * 86_400;
    let plan = codex_auth()
        .as_ref()
        .and_then(access_token)
        .and_then(jwt_claims)
        .and_then(|c| c.get(AUTH)?.get("chatgpt_plan_type").cloned())
        .unwrap_or_else(|| json!("plus"));
    let ids = json!({
        "chatgpt_account_id": "openherd-gate-account",
        "chatgpt_plan_type": plan,
        "chatgpt_user_id": "openherd-gate-user",
        "user_id": "user-openherd-gate",
    });
    let fake = |claims: &Value| {
        format!(
            "{}.{}.openherd",
            b64url(&json!({"alg": "none", "typ": "JWT"})),
            b64url(claims)
        )
    };
    json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": fake(&json!({
                "email": "agent@openherd.invalid", "iat": iat, "exp": later, AUTH: ids,
            })),
            "access_token": fake(&json!({"iat": iat, "exp": later, AUTH: ids})),
            "refresh_token": DUMMY,
            "account_id": "openherd-gate-account",
        },
        "last_refresh": format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        ),
    })
}
