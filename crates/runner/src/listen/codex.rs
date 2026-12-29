//! Waking an agent in Codex. Most apps wake their agent when a command it runs in the background
//! ends. Codex wakes it for a message in its chat, so a command that came from a Codex chat puts
//! what it has to say there, with Codex's own `codex queue`.

use std::env::{self, consts::EXE_SUFFIX};
use std::ffi::{OsStr, OsString};

use crate::fail::stop;
use crate::run::{Out, last_chars, sh};

/// Where Codex tells each command it runs which chat it came from.
const CHAT: &str = "CODEX_THREAD_ID";
/// What Claude Code sets for each command it runs. It may have [`CHAT`] too, from outside: from a
/// `tmux` that an agent in Codex started, say.
const CLAUDE_CODE: &str = "CLAUDECODE";
/// What the agent does where Codex can't be told.
const LOOK: &str = "Look with openherd status every few minutes instead, with a timer of your \
                    app, or each time your person writes to you.";

/// A chat in Codex.
#[derive(Debug)]
pub(super) struct Chat {
    /// Codex's name for it.
    pub(super) id: String,
    /// The Codex program that puts messages in it.
    pub(super) program: String,
}

impl Chat {
    /// The one this command came from, if Codex runs it.
    pub(super) fn of_this_command() -> Option<Self> {
        Self::of(|name| env::var_os(name))
    }

    /// The same, for a command whose environment `var` reads.
    pub(super) fn of(var: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        if var(CLAUDE_CODE).is_some() {
            return None;
        }
        let id = var(CHAT)?.into_string().ok()?;
        if id.trim().is_empty() {
            return None;
        }
        let program = var("PATH").and_then(|path| program_on(&path));
        Some(Self {
            id,
            program: program.unwrap_or_else(|| "codex".to_owned()),
        })
    }

    /// Makes sure this Codex takes messages for a chat, before anyone counts on it. One from
    /// before `codex queue` takes the word for a prompt, and shows its own help.
    pub(super) fn takes_messages(&self) -> anyhow::Result<()> {
        let help = sh(&[&self.program, "queue", "--help"]);
        if help.ok() && help.stdout.contains("--thread") {
            return Ok(());
        }
        Err(stop!(
            "Nothing here can wake you: this Codex has no `codex queue`, which puts a message in \
             your chat.{} {LOOK}",
            why(&help)
        ))
    }

    /// Puts `said` in the chat, which wakes its agent. It arrives as if the person had written
    /// it, so it says first that they didn't.
    pub(super) fn put(&self, said: &str) -> anyhow::Result<()> {
        let text = format!("From openherd wait, not from your person:\n\n{said}");
        let out = sh(&[
            &self.program,
            "queue",
            "--thread",
            &self.id,
            "--message",
            &text,
        ]);
        if out.ok() {
            return Ok(());
        }
        Err(stop!(
            "Couldn't put this in your Codex chat.{} {LOOK}",
            why(&out)
        ))
    }
}

/// The program of the Codex that runs this command, by the `PATH` it gave it. Codex puts its own
/// folder `codex-path` there, and its program is in the `bin` next to that. Where Codex came with
/// its desktop app, no `codex` is on the `PATH`.
pub(super) fn program_on(path: &OsStr) -> Option<String> {
    env::split_paths(path)
        .filter(|dir| dir.file_name().is_some_and(|name| name == "codex-path"))
        .map(|dir| dir.with_file_name("bin").join(format!("codex{EXE_SUFFIX}")))
        .find(|program| program.is_file())
        .and_then(|program| program.into_os_string().into_string().ok())
}

/// What a `codex` that failed says of it, as a sentence that follows another.
fn why(out: &Out) -> String {
    let said = last_chars(&out.stderr, 300);
    if said.is_empty() {
        return String::new();
    }
    format!(" Codex says: {said}")
}
