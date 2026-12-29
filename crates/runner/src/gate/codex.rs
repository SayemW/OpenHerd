//! Codex's `ChatGPT` sign-in at the gate. A copy of the person's own Codex sign-in
//! (`/secrets/codex_auth.json`) goes as it is: a refresh rotates the refresh token, so refreshing
//! it here would sign their own Codex out. Their Codex refreshes it as it's used, and the runner
//! copies it again as it starts an agent. The sign-in `openherd login codex` made
//! (`/secrets/codex_login.json`) is the gate's alone: the gate refreshes it as Codex does, near its
//! access token's end or once `ChatGPT` turned it down (the request goes again, once:
//! `proxy::forward`), and keeps what each refresh gives in its own folder
//! (`keys/codex_login.json`), since the refresh token it used stops working.
//!
//! How Codex refreshes (openai/codex, `codex-rs/login/src/auth/manager.rs` and
//! `codex-rs/login/src/oauth/client.rs`): a JSON POST of `grant_type`, `client_id` and
//! `refresh_token` to `https://auth.openai.com/oauth/token`, with Codex's own client id, once the
//! access token's `exp` is 5 minutes off (or, with none it can read, 8 days after `last_refresh`),
//! and after a 401. The answer holds a new access token, id token and refresh token.

use std::sync::PoisonError;

use base64::Engine as _;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::keys::{Object, json_file, text};
use super::state::Gate;
use crate::paths::now;
use crate::signin::{CODEX_AUTH, CODEX_LOGIN};

/// Where `ChatGPT`'s sign-ins are refreshed.
const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
/// Codex's own OAuth client, which its sign-in was made with.
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// How long before its access token's end the sign-in is refreshed, in seconds (Codex's 5 minutes).
const MARGIN: f64 = 300.0;
/// How old a sign-in whose access token names no end may be before it's refreshed, in seconds
/// (Codex's 8 days).
const STALE: f64 = 8.0 * 86_400.0;
/// How long the gate waits between refreshes that keep failing, in seconds.
const RETRY: f64 = 30.0;

/// Why a Codex model call is refused once the sign-in ended and couldn't be refreshed.
pub(crate) const ENDED: &str = "the gate's Codex sign-in ended, and ChatGPT didn't refresh it; \
                                your person can sign in again with `openherd login codex`";

/// The claims of a JWT, unchecked: None when it isn't one.
pub(super) fn claims(token: &str) -> Option<Value> {
    let part = token.split('.').nth(1)?;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD_INDIFFERENT
        .decode(part)
        .ok()?;
    serde_json::from_slice(&raw).ok()
}

/// A sign-in's tokens, as Codex keeps them.
fn tokens(auth: &Object) -> Option<Object> {
    auth.get("tokens")?.as_object().cloned()
}

/// A sign-in's access token.
fn access(auth: &Object) -> Option<String> {
    tokens(auth).and_then(|t| text(&t, "access_token").map(str::to_string))
}

/// When a sign-in's access token ends, in seconds since 1970, if it says.
fn ends(auth: &Object) -> Option<f64> {
    claims(&access(auth)?)?.get("exp")?.as_f64()
}

/// When a sign-in was got or last refreshed (Codex's `last_refresh`), if it says.
fn got_at(auth: &Object) -> Option<f64> {
    let at = OffsetDateTime::parse(text(auth, "last_refresh")?, &Rfc3339).ok()?;
    Some((at - OffsetDateTime::UNIX_EPOCH).as_seconds_f64())
}

impl Gate {
    /// Codex's sign-in as the gate holds it now, and whether the gate refreshes it: a copy of the
    /// person's own first (never refreshed here), else the one `openherd login codex` made, as the
    /// gate last refreshed it. None if there's none.
    fn codex_held(&self) -> Option<(Object, bool)> {
        if let Some(own) = json_file(&self.secrets, CODEX_AUTH) {
            return Some((own, false));
        }
        let login = json_file(&self.keys(), CODEX_LOGIN)
            .or_else(|| json_file(&self.secrets, CODEX_LOGIN))?;
        Some((login, true))
    }

    /// Codex's sign-in: its access token, and the `ChatGPT` account it's for, as the gate holds
    /// them now (nothing is refreshed).
    pub(crate) fn codex_tokens(&self) -> (Option<String>, Option<String>) {
        let tokens = self
            .codex_held()
            .and_then(|(auth, _)| tokens(&auth))
            .unwrap_or_default();
        (
            text(&tokens, "access_token").map(str::to_string),
            text(&tokens, "account_id").map(str::to_string),
        )
    }

    /// Whether the Codex sign-in the gate holds is one it refreshes: the one `openherd login
    /// codex` made.
    pub(crate) fn refreshes_codex(&self) -> bool {
        self.codex_held().is_some_and(|(_, refreshed)| refreshed)
    }

    /// The access token for a Codex model call. The one `openherd login codex` made is refreshed
    /// first when it's due, and is None once it ended and couldn't be refreshed; a copy of the
    /// person's own goes as it is. Blocks: a refresh.
    pub(crate) fn codex_access(&self) -> Option<String> {
        let (auth, refreshed) = self.codex_held()?;
        if !refreshed || !self.codex_due(&auth) {
            return access(&auth);
        }
        let _one_at_a_time = self
            .refreshing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // Another request may have refreshed it meanwhile: the refresh token this one read is
        // spent then, and ChatGPT would turn it down.
        let (auth, refreshed) = self.codex_held()?;
        if !refreshed || !self.codex_due(&auth) {
            return access(&auth);
        }
        let alive = ends(&auth).is_none_or(|end| end > now());
        let failed = || self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        // A refresh that failed isn't tried again at once: ChatGPT is down or said no.
        if failed()
            .get(CODEX_LOGIN)
            .is_some_and(|t| *t > now() - RETRY)
        {
            return access(&auth).filter(|_| alive);
        }
        if let Some(fresh) = self.refresh_codex(auth.clone()) {
            failed().remove(CODEX_LOGIN);
            return Some(fresh);
        }
        failed().insert(CODEX_LOGIN.to_string(), now());
        access(&auth).filter(|_| alive)
    }

    /// Whether Codex's sign-in is due a refresh, as Codex judges it: its access token near its end
    /// (or, naming no end, 8 days old), or turned down since it was got.
    fn codex_due(&self, auth: &Object) -> bool {
        let got = got_at(auth);
        let near_end = match ends(auth) {
            Some(end) => end <= now() + MARGIN,
            None => got.is_some_and(|at| at < now() - STALE),
        };
        let turned = self.turned.lock().unwrap_or_else(PoisonError::into_inner);
        near_end
            || turned
                .get(CODEX_LOGIN)
                .is_some_and(|t| *t > got.unwrap_or(0.0) + 60.0)
    }

    /// Refreshes the sign-in `openherd login codex` made as Codex does, and keeps what `ChatGPT`
    /// gives (the old refresh token stops working) in the gate's folder: the new access token, or
    /// None if it can't. Blocks.
    fn refresh_codex(&self, mut auth: Object) -> Option<String> {
        let mut tokens = tokens(&auth)?;
        let body = json!({
            "client_id": CLIENT_ID,
            "grant_type": "refresh_token",
            "refresh_token": text(&tokens, "refresh_token")?,
        });
        let got = self.outside.post_json(TOKEN_URL, &[], &body).ok()?;
        let fresh = got.get("access_token")?.as_str()?.to_string();
        if fresh.is_empty() {
            return None;
        }
        for name in ["access_token", "id_token", "refresh_token"] {
            if let Some(new) = got.get(name).and_then(Value::as_str)
                && !new.is_empty()
            {
                tokens.insert(name.into(), new.into());
            }
        }
        auth.insert("tokens".into(), Value::Object(tokens));
        let stamp = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .unwrap_or_default();
        auth.insert("last_refresh".into(), stamp.into());
        // Whole or not at all: a half-written copy would leave only the spent refresh token.
        let file = self.keys().join(CODEX_LOGIN);
        let _ = crate::connect::store::save(&file, &Value::Object(auth).to_string());
        Some(fresh)
    }
}
