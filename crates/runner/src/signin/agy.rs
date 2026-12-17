//! In Antigravity's sign-in container, once `agy login` signed in: keeps what the gate needs to
//! use and refresh the sign-in (its refresh token, and Antigravity's public client, from its own
//! program), and a copy for the box with placeholders in place of every key.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;
use regex::bytes::Regex;
use serde_json::{Map, Value, json};

use super::net::{self, Ask, Body};
use super::{tell, truthy};
use crate::fail::stop;
use crate::run::DUMMY;

/// Antigravity's program in the box's image: its public client is written in it.
pub(super) const PROGRAM: &str = "/usr/local/bin/agy";
/// Where Google refreshes a sign-in.
pub(super) const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
/// The start of Antigravity's sign-in files' names.
const TOKEN_FILES: &str = "antigravity-oauth-token";

/// Keeps Antigravity's sign-in from `home/.gemini/antigravity-cli`, with its client from `agy`
/// (its program), in `home/out/login.json`.
pub(super) fn keep(home: &Path, agy: &Path) -> anyhow::Result<()> {
    let files = token_files(&home.join(".gemini").join("antigravity-cli"))?;
    let Some((name, text)) = files.iter().find(|(n, _)| !n.ends_with("-session")) else {
        return Err(stop!("Antigravity saved no sign-in."));
    };
    let saved: Value = serde_json::from_str(text)?;
    let Some(token) = saved.get("token").and_then(Value::as_object) else {
        return Err(stop!("Antigravity's sign-in has no token."));
    };
    let Some(refresh) = token.get("refresh_token") else {
        return Err(stop!("Antigravity's sign-in has no refresh token."));
    };
    let program = fs::read(agy).with_context(|| format!("reading {}", agy.display()))?;
    let client = client_of(&program, truthy(saved.get("unified")));
    let secret = if client.is_empty() {
        String::new()
    } else {
        working_secret(&program, &client, refresh.as_str().unwrap_or(""))
    };
    if secret.is_empty() {
        // The sign-in is kept anyway: `openherd doctor` says what's missing.
        tell(
            "Antigravity is signed in, but its client wasn't found; the gate can't refresh it yet.",
        );
    }
    let kept = json!({
        "refresh_token": refresh,
        "client_id": client,
        "client_secret": secret,
        "box": for_the_box(&files, name, &saved, token),
    });
    fs::write(home.join("out").join("login.json"), kept.to_string())?;
    Ok(())
}

/// Antigravity's sign-in files, by name: their text.
fn token_files(dir: &Path) -> anyhow::Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    let entries = fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(TOKEN_FILES) && entry.path().is_file() {
            files.insert(name, fs::read_to_string(entry.path())?);
        }
    }
    Ok(files)
}

/// Antigravity's public client id, from its program: the unified sign-in's, or the older one's.
/// Empty when it isn't there.
pub(super) fn client_of(program: &[u8], unified: bool) -> String {
    let want: &[u8] = if unified {
        b"884354919052"
    } else {
        b"1071006060591"
    };
    let Ok(ids) = Regex::new(r"(?-u)[0-9]+-[a-z0-9]{32}\.apps\.googleusercontent\.com") else {
        return String::new();
    };
    ids.find_iter(program)
        .map(|m| m.as_bytes())
        .find(|id| id.starts_with(want))
        .map_or_else(String::new, |id| String::from_utf8_lossy(id).into_owned())
}

/// The secret, written in Antigravity's program, that refreshes this sign-in with `client`: each
/// is tried with Google. Empty when none works.
fn working_secret(program: &[u8], client: &str, refresh: &str) -> String {
    let Ok(secrets) = Regex::new(r"(?-u)GOCSPX-[A-Za-z0-9_-]{28}") else {
        return String::new();
    };
    let all: BTreeSet<&[u8]> = secrets.find_iter(program).map(|m| m.as_bytes()).collect();
    all.into_iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .find(|secret| {
            let fields = [
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh),
                ("client_id", client),
                ("client_secret", secret.as_str()),
            ];
            let ask = Ask {
                url: GOOGLE_TOKEN,
                headers: &[],
                body: Body::Form(&fields),
                timeout: Duration::from_secs(20),
            };
            net::send(&ask).is_ok()
        })
        .unwrap_or_default()
}

/// The sign-in files as the box holds them, by name: the sign-in with placeholders for its keys
/// and no id token, and the other files that hold no Google key.
fn for_the_box(
    files: &BTreeMap<String, String>,
    name: &str,
    saved: &Value,
    token: &Map<String, Value>,
) -> Value {
    let mut inner: Map<String, Value> = token
        .iter()
        .filter(|(k, _)| k.as_str() != "id_token")
        .map(|(k, v)| {
            let v = if k == "access_token" || k == "refresh_token" {
                json!(DUMMY)
            } else {
                v.clone()
            };
            (k.clone(), v)
        })
        .collect();
    inner.insert("expiry".into(), json!("2036-01-01T00:00:00Z"));
    let mut boxed = saved.as_object().cloned().unwrap_or_default();
    boxed.insert("id_token_email".into(), json!("agent@openherd.invalid"));
    boxed.insert("token".into(), Value::Object(inner));
    boxed.remove("id_token");
    let mut out = Map::new();
    out.insert(name.to_string(), json!(Value::Object(boxed).to_string()));
    for (n, text) in files {
        if n != name && !text.contains("ya29.") && !text.contains("1//") {
            out.insert(n.clone(), json!(text));
        }
    }
    Value::Object(out)
}
