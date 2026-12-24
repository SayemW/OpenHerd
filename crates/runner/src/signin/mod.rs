//! The person's sign-ins, which only the gate gets: the agent CLIs' (Claude Code's setup token,
//! Codex's `ChatGPT` sign-in, Antigravity's and Grok Build's, Copilot's GitHub CLI key, `OpenCode`'s
//! optional key) and GitHub's, with OpenHerd's app (public repositories only). Each is kept in
//! `state/secrets/`, readable by this user only, and never printed; the box gets placeholders
//! shaped like them (`box_sign_ins`).
//!
//! Ported from `runner/openherd-run` (Python): its sign-ins section, what `put_sign_ins` put in
//! the box, and `login` (with `sign_in`), `signin_box`, `sign_in_dir`, `token_from_screen`,
//! `claude_login`, `key_check`, `key_works`, `paste_key`. Its scripts for the sign-in containers
//! (`AGY_KEEP`, `GROK_KEEP`) are this binary's own helpers there: `openherd signin-helper`.

mod agy;
mod browser;
mod claude;
mod codex;
mod github;
mod grok;
mod keys;
mod login;
mod net;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde_json::Value;

// What the runner's other parts call.
pub(crate) use codex::{CodexFrom, codex_expiry};
pub(crate) use github::{github_key, github_login};
pub(crate) use keys::{
    box_sign_ins, copy_again, has_key, private_dirs, real_keys, save_keys, sign_in_message,
    signed_in,
};
pub(crate) use login::{SIGN_IN, login};

/// Antigravity's sign-in at the gate: what refreshes it, and the box's copy.
pub(crate) const AGY_LOGIN: &str = "antigravity_google.json";
/// Grok Build's sign-in at the gate: its key, what refreshes it, and the box's copy.
pub(crate) const GROK_LOGIN: &str = "grok_login.json";
/// GitHub's sign-in at the gate, with OpenHerd's app.
pub(crate) const GITHUB_LOGIN: &str = "github_login.json";
/// Codex's sign-in as the gate reads it: a copy of the person's own Codex sign-in, which the gate
/// uses as it is (their Codex refreshes it).
pub(crate) const CODEX_AUTH: &str = "codex_auth.json";
/// Codex's sign-in that `openherd login codex` made, which the gate refreshes itself, keeping
/// what it refreshed in `keys/` under the same name.
pub(crate) const CODEX_LOGIN: &str = "codex_login.json";
/// Copilot's sign-in that `openherd login copilot` made.
const COPILOT_LOGIN: &str = "copilot_login";
/// Copilot's key as the gate reads it, while an agent here runs Copilot.
pub(crate) const COPILOT_TOKEN: &str = "copilot_token";

/// What runs in a throwaway sign-in container (from the box's image): the helpers `login` uses
/// there, after the CLI's own sign-in. Each keeps what the gate needs to use and refresh the
/// sign-in, and a copy for the box with placeholders in place of every key, in `~/out/login.json`.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum Helper {
    /// Keeps Antigravity's sign-in, once `agy login` signed in.
    KeepAntigravity,
    /// Keeps Grok Build's sign-in, once `grok login` signed in.
    KeepGrok,
}

/// Runs a sign-in helper, in its container.
pub(crate) fn helper(cmd: &Helper) -> anyhow::Result<()> {
    let home = crate::paths::home();
    match cmd {
        Helper::KeepAntigravity => agy::keep(&home, Path::new(agy::PROGRAM)),
        Helper::KeepGrok => grok::keep(&home),
    }
}

/// Opens `url` in the person's browser, if there is one.
pub(crate) fn webbrowser_open(url: &str) {
    #[cfg(test)]
    OPENED.with(|o| o.borrow_mut().push(url.to_string()));
    // No browser here: the person opens the link themselves.
    #[cfg(not(test))]
    let _ = open::that_detached(url);
}

/// Prints a line for the person (in tests, kept to look at too).
fn tell(text: &str) {
    #[cfg(test)]
    SAID.with(|s| s.borrow_mut().push(text.to_string()));
    crate::ui::say(text);
}

/// Waits `secs` seconds (in tests, only notes it).
fn pause(secs: u64) {
    #[cfg(test)]
    PAUSES.with(|p| p.borrow_mut().push(secs));
    #[cfg(not(test))]
    std::thread::sleep(std::time::Duration::from_secs(secs));
}

#[cfg(test)]
thread_local! {
    /// What `tell` said, on this thread.
    static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// What `webbrowser_open` was asked to open, on this thread.
    static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// How long `pause` was asked to wait, on this thread.
    static PAUSES: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The person's home folder, where their own CLIs keep their sign-ins. A test has one of its own,
/// in its state folder: tests never read the person's.
fn person_home() -> PathBuf {
    if cfg!(test) {
        crate::paths::state().join("home")
    } else {
        crate::paths::home()
    }
}

/// A JSON file's contents, if it's there and is JSON.
fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// Whether a JSON value counts as set, as Python's `bool()` reads it.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// A whole number from JSON, written as a number or in digits: `default` when there's none.
fn int_of(v: Option<&Value>, default: u64) -> u64 {
    v.and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
    })
    .unwrap_or(default)
}

/// A text from JSON at `key`, if it's one.
fn text_at<'a>(v: Option<&'a Value>, key: &str) -> Option<&'a str> {
    v?.get(key)?.as_str()
}
