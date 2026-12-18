//! Restarting the box under its agents, as `openherd update` does: each agent comes back as it
//! was. Its terminal runs again in its conversation if it ran, and its listener, now this program,
//! if one ran. An agent stopped mid-step, working or asking its person something, hears so as its
//! first line, and carries on.
//!
//! And reopening each agent's app in its conversation once the box's connections change
//! (`openherd connect`), so the app reads them: at once if the agent is idle, else by its
//! listener once it is. None is stopped mid-step.

use std::path::PathBuf;

use crate::agents::{Meta, agents};
use crate::fail::said;
use crate::paths::path;
use crate::sandbox::{launch, relaunch};

use super::hearing::QUIET;
use super::listening::{Ears, Sight};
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

/// The file that asks for the agent's app to be reopened once it's idle. Whoever takes it away
/// reopens it; starting its terminal takes it away too.
pub(crate) fn reopen_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.reopen")])
}

/// Whether the agent's terminal (`screen`, None when it isn't running) may be stopped now: the
/// agent is neither working nor asking its person something, and no one has pressed a key in it
/// for `QUIET` seconds.
fn idle(meta: &Meta, screen: Option<&str>, quiet: f64) -> bool {
    screen.is_some_and(|s| !mid_step(meta, s)) && quiet >= QUIET
}

/// Reopens the agent's app in its conversation if that was asked for and it's idle: whether it
/// did. The ask is taken away first, so only one taker reopens it.
fn reopen_if_asked(meta: &Meta, screen: Option<&str>, quiet: f64) -> anyhow::Result<bool> {
    if !idle(meta, screen, quiet) || std::fs::remove_file(reopen_file(&meta.name)).is_err() {
        return Ok(false);
    }
    relaunch(meta)?;
    Ok(true)
}

/// The listener's part: reopens the agent's app as [`reopen_if_asked`] does, as its terminal was
/// just seen (`sight`), and notes it in its log (`ears`). Whether it did, or tried.
pub(crate) fn reopen_seen(meta: &Meta, sight: &Sight, ears: &Ears) -> bool {
    let name = &meta.name;
    match reopen_if_asked(meta, sight.screen.as_deref(), sight.quiet) {
        Ok(false) => return false,
        Ok(true) => ears.note(&format!(
            "reopened {name}'s app in its conversation, for the box's connections"
        )),
        Err(e) => ears.note(&format!("couldn't reopen {name}'s app: {}", said(&e))),
    }
    true
}

/// The agents whose terminals ran when the box's connections changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Reopened {
    /// Reopened in their conversations.
    pub(crate) now: Vec<String>,
    /// Mid-step, or typed into: their listeners reopen them once they're idle.
    pub(crate) later: Vec<String>,
    /// Not reopened, and why.
    pub(crate) failed: Vec<(String, String)>,
}

/// Reopens the app of every agent whose terminal runs, in its conversation, so it reads the box's
/// connections as they are now: those that are idle at once, the others once they are.
pub(crate) fn reopen_all() -> Reopened {
    let mut done = Reopened::default();
    for meta in agents() {
        let (screen, quiet) = look(&meta.name);
        if screen.is_none() {
            continue;
        }
        let name = meta.name.clone();
        let asked = std::fs::write(reopen_file(&name), "").map_err(anyhow::Error::from);
        match asked.and_then(|()| reopen_if_asked(&meta, screen.as_deref(), quiet)) {
            Ok(true) => done.now.push(name),
            Ok(false) => done.later.push(name),
            Err(e) => done.failed.push((name, said(&e))),
        }
    }
    done
}
