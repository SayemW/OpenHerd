//! Restarting the box under its agents, as `openherd update` does: each agent comes back as it
//! was. Its terminal runs again in its conversation if it ran, and its listener, now this program,
//! if one ran. An agent stopped mid-step, working or asking its person something, hears so as its
//! first line, and carries on.

use crate::agents::{Meta, agents};
use crate::sandbox::launch;

use super::process::{halt_listener, listener_pid};
use super::terminal::{asking, look, working};

/// The first line an agent stopped mid-step hears.
pub(crate) const MID_STEP: &str = "[OpenHerd runner] OpenHerd was updated, which restarted this \
                                   terminal in the middle of a step. The conversation is as it was.";

/// The agents as they were before the restart.
#[derive(Debug, Default)]
pub(crate) struct Before {
    /// Those whose terminal ran, and whether each was mid-step.
    terminals: Vec<(Meta, bool)>,
    /// Those whose listener ran.
    listeners: Vec<String>,
}

/// Whether an agent's screen shows it mid-step: working, or asking its person something.
pub(crate) fn mid_step(meta: &Meta, screen: &str) -> bool {
    working(meta, screen) || asking(screen).is_some()
}

/// Notes how each agent is, and stops their listeners, before the box goes down: they'd find no
/// terminal, and they run the program this one replaces.
pub(crate) fn before_restart() -> Before {
    let mut before = Before::default();
    for meta in agents() {
        if listener_pid(&meta.name).is_some() && halt_listener(&meta.name).is_ok() {
            before.listeners.push(meta.name.clone());
        }
        if let Some(screen) = look(&meta.name).0 {
            let mid = mid_step(&meta, &screen);
            before.terminals.push((meta, mid));
        }
    }
    before
}

/// Brings each agent back as it was, once the box runs again.
pub(crate) fn after_restart(before: &Before) -> anyhow::Result<()> {
    for (meta, mid) in &before.terminals {
        launch(meta, mid.then_some(MID_STEP))?;
    }
    for name in &before.listeners {
        super::spawn_listener(name)?;
    }
    Ok(())
}
