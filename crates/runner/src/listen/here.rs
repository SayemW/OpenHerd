//! The agents on this computer and what each is doing, for the screens and `openherd status`.

use super::mark::marked;
use super::parting::leave_file;
use super::spent::spent;
use super::terminal::{Seen, asking, looks, working};
use crate::agents::{Meta, agents};
use crate::ui::State;

/// An agent on this computer.
#[derive(Debug, Clone)]
pub(crate) struct Here {
    /// The agent.
    pub(crate) meta: Meta,
    /// What it's doing: as its terminal shows it, unless it's being started, or was asked to leave
    /// its project (`ask_to_leave`) and is on its way.
    pub(crate) state: State,
}

/// The agents on this computer, each with what it's doing now. One look into the box for them all.
pub(crate) fn here() -> Vec<Here> {
    let screens = looks();
    agents()
        .into_iter()
        .map(|meta| {
            let state = state(&meta, screens.get(&meta.name));
            Here { meta, state }
        })
        .collect()
}

/// What the agent is doing: as `on_screen` says, unless it's being started or on its way out.
pub(super) fn state(meta: &Meta, seen: Option<&Seen>) -> State {
    if leave_file(&meta.name).exists() {
        State::Leaving
    } else if seen.is_none() && marked(&meta.name) {
        State::Starting
    } else {
        on_screen(meta, seen)
    }
}

/// What the agent is doing, from its terminal (None when it isn't running). An app whose usage has
/// run out may still show itself at work (`OpenCode` retries), so that comes first. One that asked
/// its person something may work on meanwhile.
fn on_screen(meta: &Meta, seen: Option<&Seen>) -> State {
    let Some(Seen { screen, question }) = seen else {
        return State::Stopped;
    };
    if let Some(ran_out) = spent(meta, screen) {
        return State::OutOfUsage(ran_out.back_said());
    }
    match question.clone().or_else(|| asking(screen)) {
        Some(q) => State::Asking(q),
        None if working(meta, screen) => State::Working,
        None => State::Waiting,
    }
}
