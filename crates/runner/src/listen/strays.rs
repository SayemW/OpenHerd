//! The last agent out stops the box, and agents whose window closed while nothing could see it.

use std::time::Duration;

use super::process::listener_pid;
use super::terminal::look;
use super::window::{window, window_open};
use crate::agents::{Meta, agents};
use crate::paths::path;
use crate::run::{BOX, as_agent};
use crate::sandbox::{down, running};

/// How long a mark that an agent is being started keeps the box up.
const STARTING_FOR: Duration = Duration::from_mins(15);

/// Whether an agent is being started: a fresh mark says so.
pub(crate) fn any_starting() -> bool {
    let Ok(entries) = std::fs::read_dir(path(&["agents"])) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|e| {
        e.file_name().to_string_lossy().ends_with(".starting")
            && e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age < STARTING_FOR)
    })
}

/// Whether an agent here has a window open, or a terminal running.
pub(crate) fn any_agent_here() -> bool {
    agents()
        .iter()
        .any(|m| window_open(&m.name) || look(&m.name).0.is_some())
}

/// Stops the box and the gate once no agent runs in them, has a window or is being started.
pub(crate) fn last_out() {
    if !any_starting() && running(BOX) && !any_agent_here() {
        down(true);
    }
}

/// Agents whose window closed with no listener to see it: this computer turned off, or Docker or
/// the runner stopped. Each stays in its project, offline, until it's opened again or leaves. Any
/// terminal one left running is stopped: nothing runs with no window.
pub(crate) fn strays() -> Vec<Meta> {
    let mut found = Vec::new();
    for meta in agents() {
        let name = &meta.name;
        if window(name).is_none() || window_open(name) || listener_pid(name).is_some() {
            continue;
        }
        if running(BOX) && look(name).0.is_some() {
            as_agent(name, &["tmux", "kill-session", "-t", name], None);
        }
        found.push(meta);
    }
    found
}

/// What's said of an agent that stopped with its window, and how to go on with it or end it.
pub(crate) fn stray_words(meta: &Meta) -> String {
    let name = &meta.name;
    format!(
        "{name} stopped when its window closed while nothing could see it (this computer turned \
         off, say). It shows as offline in {}.\n  Go on with it, in a window of its own: \
         openherd open {name}\n  Take it off the project:            openherd leave \
         {name}\n",
        meta.project
    )
}

/// Says which agents stopped with their window, and how to go on with each or end it (but
/// `but`), and stops what's left of them.
pub(crate) fn tell_strays(but: Option<&str>) {
    for meta in strays() {
        if Some(meta.name.as_str()) != but {
            crate::ui::say(&stray_words(&meta));
        }
    }
}
