//! The person's keys, which only the gate holds: their sign-ins in `/secrets`, and in
//! `/gate/keys` the agents' OpenHerd keys and the sign-ins the gate refreshed itself. Sign-ins
//! that expire are refreshed here near their end, so the box only ever holds placeholders.

use std::io::{self, Write as _};
use std::path::Path;
use std::sync::PoisonError;

use base64::Engine as _;
use serde_json::{Map, Value};

use super::state::Gate;
use crate::paths::now;

/// A JSON object read from a file.
type Object = Map<String, Value>;

/// Codex's placeholder account ids in the box, and the claims of the real sign-in they stand for.
pub(crate) const FAKE_IDS: [(&str, &str); 3] = [
    ("openherd-gate-account", "chatgpt_account_id"),
    ("openherd-gate-user", "chatgpt_user_id"),
    ("user-openherd-gate", "user_id"),
];

const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
const GITHUB_TOKEN: &str = "https://github.com/login/oauth/access_token";

/// A JSON object in `dir/name`; None if it's missing, unreadable, not an object, or empty.
pub(super) fn json_file(dir: &Path, name: &str) -> Option<Object> {
    let raw = std::fs::read(dir.join(name)).ok()?;
    match serde_json::from_slice(&raw).ok()? {
        Value::Object(map) if !map.is_empty() => Some(map),
        _ => None,
    }
}

/// A string field, if it's a non-empty string.
fn text<'a>(object: &'a Object, key: &str) -> Option<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// A number, or a string that holds one (as Python's `float` reads it); 0 otherwise.
fn number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// How long a fresh access token lasts, from an answer's `expires_in` (an hour if it doesn't say).
pub(super) fn lasts(answer: &Value) -> f64 {
    match answer.get("expires_in") {
        None | Some(Value::Null) => 3600.0,
        some => number(some).trunc(),
    }
}

impl Gate {
    /// A sign-in kept as one key, a file of its own in `/secrets`; None if it's missing or empty.
    pub(crate) fn secret(&self, name: &str) -> Option<String> {
        let raw = std::fs::read_to_string(self.secrets.join(name)).ok()?;
        Some(raw.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// A sign-in kept at the gate that expires (Grok Build's, and GitHub's when its app gives
    /// expiring keys), refreshed near its end at `token_url`. A refresh may bring a new refresh
    /// token, so the gate keeps the newest in its own folder until the person signs in again.
    /// Blocks: a refresh.
    fn fresh_login(&self, name: &str, token_url: fn(&Object) -> String) -> Option<String> {
        let mut login = json_file(&self.keys(), name).or_else(|| json_file(&self.secrets, name))?;
        let key = text(&login, "key")?.to_string();
        let refresh = text(&login, "refresh_token").map(str::to_string);
        if number(login.get("expires_at")) > now() + 300.0 || refresh.is_none() {
            return Some(key);
        }
        let (Some(refresh), Some(client)) = (refresh, text(&login, "client_id")) else {
            return Some(key);
        };
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", client),
        ];
        let Ok(got) = self.outside.post_form(&token_url(&login), &fields) else {
            return Some(key);
        };
        let Some(fresh) = got.get("access_token").and_then(Value::as_str) else {
            return Some(key);
        };
        let kept = got
            .get("refresh_token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&refresh)
            .to_string();
        login.insert("key".into(), fresh.into());
        login.insert("refresh_token".into(), kept.into());
        login.insert("expires_at".into(), (now() + lasts(&got)).into());
        let _ = write_private(
            &self.keys().join(name),
            &Value::Object(login).to_string(),
            false,
        );
        Some(fresh.to_string())
    }

    /// Grok Build's sign-in, refreshed at its issuer.
    pub(crate) fn grok_access(&self) -> Option<String> {
        self.fresh_login("grok_login.json", |login| {
            let issuer = login
                .get("issuer")
                .and_then(Value::as_str)
                .unwrap_or("https://auth.x.ai");
            format!("{}/oauth2/token", issuer.trim_end_matches('/'))
        })
    }

    /// The person's GitHub sign-in, made with OpenHerd's GitHub app: public repositories only.
    pub(crate) fn github_key(&self) -> Option<String> {
        self.fresh_login("github_login.json", |_| GITHUB_TOKEN.to_string())
    }

    /// The person's GitHub login, saved with their sign-in, lowercased ("" if none).
    pub(crate) fn github_me(&self) -> String {
        json_file(&self.secrets, "github_login.json")
            .and_then(|login| text(&login, "login").map(str::to_lowercase))
            .unwrap_or_default()
    }

    /// A fresh access token for a Google sign-in kept at the gate. They last an hour, so the gate
    /// refreshes them itself; the box holds only a placeholder. Blocks: a refresh.
    pub(crate) fn google_access(&self, name: &str) -> Option<String> {
        {
            let access = self.access.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((token, until)) = access.get(name)
                && *until > now() + 120.0
            {
                return Some(token.clone());
            }
        }
        let login = json_file(&self.secrets, name)?;
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", text(&login, "refresh_token")?),
            ("client_id", text(&login, "client_id")?),
            ("client_secret", text(&login, "client_secret")?),
        ];
        let got = self.outside.post_form(GOOGLE_TOKEN, &fields).ok()?;
        let token = got.get("access_token")?.as_str()?.to_string();
        let mut access = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        access.insert(name.to_string(), (token.clone(), now() + lasts(&got)));
        Some(token)
    }

    /// Codex's sign-in: its access token, and the `ChatGPT` account it's for.
    pub(crate) fn codex_tokens(&self) -> (Option<String>, Option<String>) {
        let tokens = json_file(&self.secrets, "codex_auth.json")
            .and_then(|auth| auth.get("tokens").and_then(Value::as_object).cloned())
            .unwrap_or_default();
        (
            text(&tokens, "access_token").map(str::to_string),
            text(&tokens, "account_id").map(str::to_string),
        )
    }

    /// The `Authorization` that signs a request to this model service in as the person.
    /// Blocks: a refresh.
    pub(crate) fn model_key(&self, host: &str) -> Option<String> {
        let token = if host == "api.anthropic.com" {
            self.secret("claude_oauth_token")
        } else if host == "chatgpt.com" {
            self.codex_tokens().0
        } else if host.ends_with("cloudcode-pa.googleapis.com") {
            self.google_access("antigravity_google.json")
        } else if host == "cli-chat-proxy.grok.com" {
            self.grok_access()
        } else if host.ends_with("githubcopilot.com") {
            self.secret("copilot_token")
        } else {
            self.secret("opencode_api_key")
        };
        token.map(|t| format!("Bearer {t}"))
    }

    /// The agent's real OpenHerd key for a placeholder the gate gave out.
    pub(crate) fn herd_key(&self, placeholder: &str) -> Option<String> {
        let hex = placeholder.strip_prefix("herd_gate_")?;
        let shaped = hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !shaped {
            return None;
        }
        let raw = std::fs::read_to_string(self.keys().join(placeholder)).ok()?;
        Some(raw.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// Keeps an agent's real OpenHerd key at the gate: the placeholder that stands for it.
    pub(crate) fn keep_herd_key(&self, real: &str) -> io::Result<String> {
        let placeholder = format!("herd_gate_{}", uuid::Uuid::new_v4().simple());
        write_private(&self.keys().join(&placeholder), real, true)?;
        Ok(placeholder)
    }

    /// (placeholder, real id) for the person's `ChatGPT` account, from the real Codex sign-in, so
    /// the box never holds an id of the person's account.
    pub(crate) fn real_ids(&self) -> Vec<(String, String)> {
        let Some(token) = self.codex_tokens().0 else {
            return Vec::new();
        };
        let claims = token
            .split('.')
            .nth(1)
            .and_then(|part| {
                base64::engine::general_purpose::URL_SAFE_NO_PAD_INDIFFERENT
                    .decode(part)
                    .ok()
            })
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
        let Some(auth) = claims
            .as_ref()
            .and_then(|c| c.get("https://api.openai.com/auth"))
        else {
            return Vec::new();
        };
        FAKE_IDS
            .iter()
            .filter_map(|(fake, claim)| {
                let real = auth.get(*claim)?.as_str().filter(|s| !s.is_empty())?;
                Some(((*fake).to_string(), real.to_string()))
            })
            .collect()
    }
}

/// Writes `text` to `file`, readable by its owner only; `new`: only if it doesn't exist yet.
pub(super) fn write_private(file: &Path, text: &str, new: bool) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}
