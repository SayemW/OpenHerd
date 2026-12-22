//! The agents on this computer and what each is doing, for the screens and `openherd status`.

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
    /// What it's doing, as its terminal shows it.
    pub(crate) state: State,
    /// Whether it was asked to leave its project (`ask_to_leave`), and is on its way.
    pub(crate) leaving: bool,
}

/// The agents on this computer, each with what it's doing now. One look into the box for them all.
pub(crate) fn here() -> Vec<Here> {
    let screens = looks();
    agents()
        .into_iter()
        .map(|meta| Here {
            state: state(&meta, screens.get(&meta.name).map(String::as_str), None),
            leaving: leave_file(&meta.name).exists(),
            meta,
        })
        .collect()
}

/// What the agent is doing, from its terminal's screen (None when it isn't running) and its
/// `status` on OpenHerd, if known. An app whose usage has run out may still show itself at work
/// (`OpenCode` retries), so that comes first.
pub(crate) fn state(meta: &Meta, screen: Option<&str>, status: Option<String>) -> State {
    let Some(screen) = screen else {
        return State::Stopped;
    };
    if let Some(ran_out) = spent(meta, screen) {
        return State::OutOfUsage(ran_out.back_said());
    }
    match asking(screen) {
        Some(q) => State::Asking(q),
        None if working(meta, screen) => State::Working(status),
        None => State::Waiting(status),
    }
}
