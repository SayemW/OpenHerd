//! Agents whose listener stopped while their terminal went on, and the last agent out, which stops
//! the box.

use super::mark::{any_marked, marked};
use super::process::listener_pid;
use super::terminal::looks;
use crate::agents::agents;
use crate::run::BOX;
use crate::sandbox::{down, running};

/// Whether an agent here has a terminal running, or a listener, which starts its terminal again
/// when messages come for it.
pub(crate) fn any_agent_here() -> bool {
    let screens = looks();
    agents()
        .iter()
        .any(|m| screens.contains_key(&m.name) || listener_pid(&m.name).is_some())
}

/// Stops the box and the gate once no agent runs in them, or is being started.
pub(crate) fn last_out() {
    if !any_marked() && running(BOX) && !any_agent_here() {
        down(true);
    }
}

/// The agents whose terminals run with no listener: something ended it. One that's being started,
/// or leaving, isn't one of them.
pub(super) fn unheard() -> Vec<String> {
    let screens = looks();
    agents()
        .into_iter()
        .map(|m| m.name)
        .filter(|name| screens.contains_key(name) && listener_pid(name).is_none() && !marked(name))
        .collect()
}

/// Gives each agent whose terminal runs with no listener its listener back. One whose terminal
/// stopped too, as when this computer or Docker restarted, stays stopped until its person goes on
/// with it. Not while OpenHerd updates itself, which stops the listeners and starts them again.
/// Says nothing, as a window may be open: `openherd status` shows one that doesn't listen.
pub(crate) fn mend() {
    if crate::update::running() {
        return;
    }
    for name in unheard() {
        let _ = super::spawn_listener(&name); // the next look tries again
    }
}
