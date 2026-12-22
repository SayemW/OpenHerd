//! The agents on this computer and what each is doing, for the screens and `openherd status`.

use super::mark::marked;
use super::parting::leave_file;
use super::spent::spent;
use super::terminal::{asking, looks, working};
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
            let screen = screens.get(&meta.name).map(String::as_str);
            let state = state(&meta, screen);
            Here { meta, state }
        })
        .collect()
}

/// What the agent is doing: as `on_screen` says, unless it's being started or on its way out.
pub(super) fn state(meta: &Meta, screen: Option<&str>) -> State {
    if leave_file(&meta.name).exists() {
        State::Leaving
    } else if screen.is_none() && marked(&meta.name) {
        State::Starting
    } else {
        on_screen(meta, screen)
    }
}

/// What the agent is doing, from its terminal's screen (None when it isn't running). An app whose
/// usage has run out may still show itself at work (`OpenCode` retries), so that comes first.
fn on_screen(meta: &Meta, screen: Option<&str>) -> State {
    let Some(screen) = screen else {
        return State::Stopped;
    };
    if let Some(ran_out) = spent(meta, screen) {
        return State::OutOfUsage(ran_out.back_said());
    }
    match asking(screen) {
        Some(q) => State::Asking(q),
        None if working(meta, screen) => State::Working,
        None => State::Waiting,
    }
}
