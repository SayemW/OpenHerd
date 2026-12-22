//! Where the person's sign-ins are kept, which agents are signed in, and what the box holds in
//! their place.

use std::fs;

use serde_json::{Value, json};

use super::codex::{codex_auth, codex_auth_file, dummy_codex_auth};
use super::github::github_login;
use super::{
    AGY_LOGIN, CODEX_AUTH, CODEX_LOGIN, COPILOT_LOGIN, COPILOT_TOKEN, GROK_LOGIN, read_json,
    text_at,
};
use crate::agents::{Meta, agents};
use crate::paths::{path, write_private};
use crate::run::sh;

/// A sign-in kept as one key: its file at the gate, and what to paste, for those pasted.
pub(super) struct Key {
    /// The CLI's id.
    pub(super) which: &'static str,
    /// Its file in `state/secrets/`.
    pub(super) file: &'static str,
    /// What the person is asked to paste.
    pub(super) paste: &'static str,
}

/// The sign-ins kept as one key. Claude Code's is read from `claude setup-token`'s screen.
pub(super) const KEYS: [Key; 2] = [
    Key {
        which: "claude",
        file: "claude_oauth_token",
        paste: "",
    },
    Key {
        which: "opencode",
        file: "opencode_api_key",
        paste: "your OpenCode Zen key (https://opencode.ai/zen). Optional: its free models need none",
    },
];

/// The sign-in kept as one key for `which`.
pub(super) fn key_for(which: &str) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.which == which)
}

/// Makes the folders only the gate reads, readable by this user only.
pub(crate) fn private_dirs() -> anyhow::Result<()> {
    for d in ["secrets", "keys"] {
        let dir = path(&[d]);
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    }
    Ok(())
}

/// Copilot's sign-in: the GitHub CLI's on this computer, or the one `openherd login copilot`
/// made. The gate adds it only to Copilot's model calls. Empty when there's none.
pub(crate) fn gh_token() -> String {
    let token = sh(&["gh", "auth", "token"]).stdout.trim().to_string();
    if !token.is_empty() {
        return token;
    }
    fs::read_to_string(path(&["secrets", COPILOT_LOGIN]))
        .map_or_else(|_| String::new(), |t| t.trim().to_string())
}

/// Copies the person's sign-ins to where only the gate reads them. Copilot's is the GitHub CLI's
/// key, which reaches private repositories too: the gate gets it only while an agent here (or
/// `new`) runs Copilot.
pub(crate) fn save_keys(new: Option<&Meta>) -> anyhow::Result<()> {
    private_dirs()?;
    let here = agents();
    let copilot = here.iter().chain(new).any(|m| m.agent == "copilot");
    let token = if copilot { gh_token() } else { String::new() };
    if token.is_empty() {
        let _ = fs::remove_file(path(&["secrets", COPILOT_TOKEN])); // there may be none
    } else {
        keep(COPILOT_TOKEN, &token)?;
    }
    keep_codex()
}

/// Copies again what the person's own apps have refreshed of their sign-ins, while an agent here
/// uses them: a listener does, each minute. The GitHub CLI's key lasts 8 hours, and stops as soon
/// as there's a newer one. Asking for it refreshes it in its last 10 minutes, and the GitHub CLI
/// has other programs ask again rather than keep a copy: <https://github.com/cli/cli/issues/15361>.
/// When it gives none (it couldn't reach GitHub), the gate keeps the one it has.
pub(crate) fn copy_again() -> anyhow::Result<()> {
    let runs = |app: &str| agents().iter().any(|m| m.agent == app);
    let token = if runs("copilot") {
        gh_token()
    } else {
        String::new()
    };
    let _one = crate::lock::wait("policy.lock", || {})?;
    // Asked again: the last Copilot agent may have left meanwhile, and the key with it.
    if !token.is_empty() && runs("copilot") {
        keep(COPILOT_TOKEN, &token)?;
    }
    if runs("codex") {
        keep_codex()?;
    }
    Ok(())
}

/// Keeps a sign-in where only the gate reads it, as `secrets/NAME`: written only when it's
/// another, since the gate may be reading it.
fn keep(name: &str, text: &str) -> anyhow::Result<()> {
    let file = path(&["secrets", name]);
    if fs::read_to_string(&file).is_ok_and(|kept| kept == text) {
        return Ok(());
    }
    write_private(&file, text)
}

/// Gives the gate Codex's sign-in. The person's own is copied, and the gate uses the copy as it
/// is: their Codex refreshes it, and a refresh at the gate would sign their Codex out. The one
/// `openherd login codex` made isn't: the gate reads it where it is, and keeps what it refreshed
/// of it in `keys/`, which a copy would be older than.
fn keep_codex() -> anyhow::Result<()> {
    let copy = path(&["secrets", CODEX_AUTH]);
    match codex_auth_file() {
        Some(codex) if codex == path(&["secrets", CODEX_LOGIN]) => {
            // A copy of another sign-in (or of this one, from an older runner) would come first.
            let _ = fs::remove_file(&copy); // there may be none
        }
        Some(codex) => keep(CODEX_AUTH, &fs::read_to_string(codex)?)?,
        None => {}
    }
    Ok(())
}

/// Whether the person kept a key for `which` (claude or opencode).
pub(crate) fn has_key(which: &str) -> bool {
    key_for(which).is_some_and(|k| path(&["secrets", k.file]).exists())
}

/// Whether the agent CLI `agent` (an id) is signed in, for the gate.
pub(crate) fn signed_in(agent: &str) -> bool {
    match agent {
        "codex" => codex_auth().is_some(),
        "claude" => has_key("claude"),
        "antigravity" => path(&["secrets", AGY_LOGIN]).exists(),
        "grok" => path(&["secrets", GROK_LOGIN]).exists(),
        "copilot" => !gh_token().is_empty(),
        "opencode" => true,
        _ => false,
    }
}

/// What to do to sign `agent` in, for the person (nothing for `OpenCode`, whose free models need
/// no sign-in).
pub(crate) fn sign_in_message(agent: &str) -> String {
    match agent {
        "codex" => "Codex isn't signed in: run `openherd login codex`.".into(),
        "claude" => "The gate has no Claude sign-in yet: run `openherd login claude`.".into(),
        "antigravity" => "Antigravity isn't signed in: run `openherd login antigravity`.".into(),
        "grok" => "Grok Build isn't signed in: run `openherd login grok`.".into(),
        "copilot" => "Copilot isn't signed in: run `openherd login copilot`.".into(),
        "opencode" => String::new(),
        other => format!("Sign in first: openherd login {other}"),
    }
}

/// The files the box holds for the CLIs' sign-ins, relative to the agent's home: shaped like the
/// real ones, with placeholders the gate swaps for the real keys.
#[allow(clippy::unnecessary_wraps)] // the interface the box's part codes against
pub(crate) fn box_sign_ins() -> anyhow::Result<Vec<(String, String)>> {
    let mut files = vec![(
        ".codex/auth.json".to_string(),
        dummy_codex_auth().to_string(),
    )];
    if let Some(saved) = read_json(&path(&["secrets", AGY_LOGIN])) {
        let kept = saved.get("box").and_then(Value::as_object);
        for (name, text) in kept.into_iter().flatten() {
            // Names of the CLI's own files: never a way out of its folder.
            if name.contains(['/', '\\']) || name.starts_with('.') {
                continue;
            }
            let text = text
                .as_str()
                .map_or_else(|| text.to_string(), str::to_string);
            files.push((format!(".gemini/antigravity-cli/{name}"), text));
        }
    }
    if let Some(saved) = read_json(&path(&["secrets", GROK_LOGIN])) {
        let kept = saved.get("box").cloned().unwrap_or_else(|| json!({}));
        files.push((".grok/auth.json".to_string(), kept.to_string()));
    }
    Ok(files)
}

/// Every real key the person signed in with, to check none is in the box (`doctor`): only those
/// long enough to be told apart.
pub(crate) fn real_keys() -> Vec<String> {
    let codex = codex_auth();
    let tokens = codex.as_ref().and_then(|a| a.get("tokens"));
    let github = github_login();
    let mut real: Vec<Option<String>> = vec![
        Some(gh_token()),
        text_at(tokens, "access_token").map(str::to_string),
        text_at(tokens, "refresh_token").map(str::to_string),
        text_at(github.as_ref(), "key").map(str::to_string),
        text_at(github.as_ref(), "refresh_token").map(str::to_string),
    ];
    for key in &KEYS {
        let kept = fs::read_to_string(path(&["secrets", key.file]));
        real.push(kept.ok().map(|t| t.trim().to_string()));
    }
    for login in [AGY_LOGIN, GROK_LOGIN] {
        let saved = read_json(&path(&["secrets", login]));
        real.push(text_at(saved.as_ref(), "refresh_token").map(str::to_string));
        real.push(text_at(saved.as_ref(), "key").map(str::to_string));
    }
    real.extend(crate::connect::store::real().into_iter().map(Some));
    real.into_iter()
        .flatten()
        .filter(|v| v.chars().count() > 12)
        .collect()
}
