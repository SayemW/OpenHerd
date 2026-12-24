//! Keys kept as one: Claude Code's setup token, read from `claude setup-token`'s screen, and the
//! keys the person pastes (`OpenCode`'s). Each is checked with its service first, without
//! spending any model use.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::json;

use super::browser::{by_page, elsewhere};
use super::keys::{key_for, private_dirs};
use super::login::{sign_in_dir, signin_box};
use super::net::{self, Ask, Body};
use super::tell;
use crate::fail::stop;
use crate::paths::{path, write_private};
use crate::web::{WebError, service_said};

/// Where Anthropic counts a message's tokens: free, and a model-only token may do it.
pub(super) const COUNT_TOKENS: &str = "https://api.anthropic.com/v1/messages/count_tokens";

/// A terminal's escape codes, which a screen's recording holds between the words, and some CLIs
/// write whatever they write to.
pub(super) static CODES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-9;?<>=]*[ -/]*[@-~]|\x1b[()][0-9A-Za-z]|\x1b.",
    )
    .ok()
});
/// A word that may be (part of) a token.
static TOKEN_PART: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]+$").ok());
/// What Anthropic says of a token that doesn't work.
static REFUSED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)invalid|expired|revoked").ok());

/// `claude setup-token`, its screen recorded in `~/out`, so that nobody has to copy the token.
const SETUP_TOKEN: &str = "script -q -e -f -c 'claude setup-token' ~/out/screen";
/// The same with nobody at its terminal, for a browser on this computer. Claude Code opens the link
/// that comes back to it by itself in `$BROWSER`, which here writes it; the one on its screen gives
/// a code to paste. Both pipes are held open: its terminal's input never ends, and an empty line
/// takes the link's place if it ends before it opens one.
const IN_BROWSER: &str = r#"mkfifo ~/link ~/keys && exec 3<>~/link 4<>~/keys || exit
printf '#!/bin/sh\necho "$1" >~/link\n' >~/browser && chmod +x ~/browser || exit
export BROWSER=~/browser TERM=xterm-256color
(timeout 900 script -q -e -f -c 'stty cols 200; claude setup-token' ~/out/screen <&4 >/dev/null
ended=$?; echo >&3; exit $ended) &
read -r link <&3; echo "$link"; wait $!"#;

/// Signs Claude Code in: `claude setup-token` runs in a sign-in container, and the runner keeps
/// the token it shows, read from its screen.
pub(super) fn claude_login() -> anyhow::Result<()> {
    let out = sign_in_dir()?;
    let ran = if elsewhere() {
        tell("Claude Code's sign-in starts. Follow its steps; the runner keeps its token.");
        signin_box("claude", &["sh", "-c", SETUP_TOKEN], Some(&out)).map(|_| ())
    } else {
        by_page("claude", "Claude Code", IN_BROWSER, &out)
    };
    let key = ran.map(|()| token_from_screen(&out.join("screen")));
    let _ = fs::remove_dir_all(&out); // a throwaway folder
    let Some(key) = key? else {
        return Err(stop!(
            "Claude Code isn't signed in: the sign-in didn't finish, or its token didn't work. \
             Try again: openherd login claude"
        ));
    };
    write_private(&path(&["secrets", "claude_oauth_token"]), &key)?;
    tell("Claude Code is signed in, for the gate only; the box never sees the token.");
    Ok(())
}

/// The token `claude setup-token` showed, read from its screen's recording. A narrow screen wraps
/// it on two lines, so it's tried with the next words added, and the one that works is kept.
pub(super) fn token_from_screen(screen: &Path) -> Option<String> {
    let raw = String::from_utf8_lossy(&fs::read(screen).ok()?).into_owned();
    let (codes, part) = (CODES.as_ref()?, TOKEN_PART.as_ref()?);
    let plain = codes.replace_all(&raw, " ");
    // Python's split(): Unicode spaces, and the separators \x1c to \x1f.
    let words: Vec<&str> = plain
        .split(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
        .filter(|w| !w.is_empty())
        .collect();
    let mut tried = HashSet::new();
    let starts = words
        .iter()
        .enumerate()
        .filter(|(_, w)| w.starts_with("sk-ant-o"));
    for (i, _) in starts.rev() {
        let mut key = String::new();
        for word in words.iter().skip(i).take(3) {
            if !part.is_match(word) {
                break;
            }
            key.push_str(word);
            if tried.insert(key.clone()) && key_works("claude", &key) == Some(true) {
                return Some(key);
            }
        }
    }
    None
}

/// Asks the service whether the key works, without spending any model use: whether it does (None
/// when the service couldn't say), and what the service said.
pub(super) fn key_check(which: &str, key: &str) -> (Option<bool>, String) {
    if which != "claude" {
        return (None, String::new());
    }
    let auth = format!("Bearer {key}");
    let body =
        json!({"model": "claude-haiku-4-5", "messages": [{"role": "user", "content": "hi"}]});
    let ask = Ask {
        url: COUNT_TOKENS,
        headers: &[
            ("Authorization", &auth),
            ("anthropic-beta", "oauth-2025-04-20"),
            ("anthropic-version", "2023-06-01"),
            ("content-type", "application/json"),
        ],
        body: Body::Json(&body),
        timeout: Duration::from_secs(20),
    };
    match net::send(&ask) {
        Ok(_) => (Some(true), String::new()),
        Err(e @ WebError::Status(code, _)) => {
            let said = service_said(&e);
            if code >= 500 || code == 429 {
                return (None, said);
            }
            // Only a token Anthropic calls invalid is refused.
            let refused = code == 401 && REFUSED.as_ref().is_some_and(|r| r.is_match(&said));
            (Some(!refused), said)
        }
        Err(e) => (None, e.to_string()),
    }
}

/// Whether the key works for `which`'s service, asked without spending any model use: None when
/// the service couldn't say.
pub(crate) fn key_works(which: &str, key: &str) -> Option<bool> {
    key_check(which, key).0
}

/// Asks the person to paste the key for `which` (it isn't shown), and keeps it for the gate.
pub(super) fn paste_key(which: &str) -> anyhow::Result<()> {
    let what = key_for(which).map_or("the key", |k| k.paste);
    let key = rpassword::prompt_password(format!("Paste {what} (it isn't shown): "))?;
    keep_pasted(which, key.trim())
}

/// Keeps a pasted key for the gate, unless its service says it doesn't work.
pub(super) fn keep_pasted(which: &str, key: &str) -> anyhow::Result<()> {
    if key.is_empty() {
        return Err(stop!("Nothing pasted."));
    }
    let Some(file) = key_for(which).map(|k| k.file) else {
        return Err(stop!("Sign in to {which} with: openherd login {which}"));
    };
    let (works, said) = key_check(which, key);
    if works == Some(false) {
        return Err(stop!(
            "Not saved: that key doesn't work ({said}). Try again: openherd login {which}"
        ));
    }
    private_dirs()?;
    write_private(&path(&["secrets", file]), key)?;
    let checked = if works.is_some() {
        "It works. ".to_string()
    } else {
        format!("Saved, though it couldn't be checked ({said}). ")
    };
    tell(&format!(
        "{checked}It's for the gate only; the box never sees it."
    ));
    Ok(())
}
