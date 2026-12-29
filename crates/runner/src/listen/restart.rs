//! Restarting the box under its agents, as `openherd update` does: each agent comes back as it
//! was. Its terminal runs again in its conversation if it ran, and its listener, now this program,
//! if one ran. An agent the restart cut off, in the middle of a step or with work running in the
//! background (`work`), hears so as its first line, and carries on; one that was idle hears
//! nothing, since a line would wake it for nothing.
//!
//! And reopening an agent's app in its conversation once what it starts with changes, so the app
//! reads it: the box's connections (`openherd connect`) or its model (`openherd model`). At once if
//! the agent is idle, else by its listener once it is. Idle includes no background work, so none is cut off.

use std::path::PathBuf;

use crate::agents::{Meta, agents};
use crate::fail::said;
use crate::paths::path;
use crate::run::WORK;
use crate::sandbox::{launch, relaunch};

use super::hearing::QUIET;
use super::listening::{Ears, Sight};
use super::process::{halt_listener, listener_pid};
use super::spent::{OUT_LINE, spent};
use super::terminal::{asking, look, working};
use super::work::{Procs, Restart};

/// What the first line an agent the restart cut off starts with.
const RESTARTED: &str = "[OpenHerd runner] OpenHerd was updated, which restarted this terminal";

/// An agent whose terminal runs, as it is now.
#[derive(Debug)]
pub(crate) struct Now {
    /// The agent.
    meta: Meta,
    /// What it hears first if the box restarts now: None when that cuts nothing off.
    note: Option<String>,
    /// Whether it's idle: nothing to cut off, and no key pressed in its terminal for a while.
    idle: bool,
}

/// The agents as they were before the restart.
#[derive(Debug, Default)]
pub(crate) struct Before {
    /// Those whose terminal ran.
    terminals: Vec<Now>,
    /// Those whose listener ran.
    listeners: Vec<String>,
}

impl Before {
    /// Whether every agent whose terminal ran was idle.
    pub(crate) fn all_idle(&self) -> bool {
        self.terminals.iter().all(|t| t.idle)
    }
}

/// Whether an agent's screen shows it mid-step: working, or asking its person something.
pub(crate) fn mid_step(meta: &Meta, screen: &str) -> bool {
    working(meta, screen) || asking(screen).is_some()
}

/// The agent's folder in the box.
fn folder(meta: &Meta) -> String {
    format!("{WORK}/{}", meta.name)
}

/// The first line an agent hears when a restart cut it off: in the middle of a step (`mid`), or
/// with the commands `stopped` running. None when it cut nothing off.
pub(crate) fn cut_off(mid: bool, stopped: &[String]) -> Option<String> {
    if !mid && stopped.is_empty() {
        return None;
    }
    let step = if mid { " in the middle of a step" } else { "" };
    let with = if stopped.is_empty() {
        String::new()
    } else {
        format!(" Stopped with it: {}.", stopped.join(", "))
    };
    Some(format!(
        "{RESTARTED}{step}. The conversation and your home folder are as they were; /tmp is empty.{with}"
    ))
}

/// Every agent whose terminal runs, as it is now: what a restart of the box would cut off.
fn now() -> Vec<Now> {
    let procs = Procs::look();
    let mut all = Vec::new();
    for meta in agents() {
        let (screen, quiet) = look(&meta.name);
        let Some(screen) = screen else { continue };
        let stopped = procs.work(&meta.name, &folder(&meta), Restart::Box);
        let idle = idle(&meta, Some(&screen), quiet) && stopped.is_empty();
        let note = cut_off(mid_step(&meta, &screen), &stopped);
        all.push(Now { meta, note, idle });
    }
    all
}

/// Whether the box may restart now without cutting any agent off: each whose terminal runs is
/// idle, with nothing running in the background.
pub(crate) fn all_idle() -> bool {
    now().iter().all(|t| t.idle)
}

/// Notes how each agent is, and stops their listeners, before the box goes down: they'd find no
/// terminal, and they run the program this one replaces.
pub(crate) fn before_restart() -> Before {
    let mut listeners = Vec::new();
    for meta in agents() {
        if listener_pid(&meta.name).is_some() && halt_listener(&meta.name).is_ok() {
            listeners.push(meta.name);
        }
    }
    Before {
        terminals: now(),
        listeners,
    }
}

/// Brings each agent back as it was: its terminal, unless it runs (the box didn't go down), with
/// what cut it off as its first line; and its listener. Each is tried: the first failure, if any.
pub(crate) fn after_restart(before: &Before) -> anyhow::Result<()> {
    let mut failed = None;
    for t in &before.terminals {
        let name = &t.meta.name;
        if look(name).0.is_some() {
            continue;
        }
        let step = crate::ui::step(&format!("Reopening {name}"));
        match launch(&t.meta, t.note.as_deref()) {
            Ok(()) => step.done_as(&format!("{name} is back in its conversation")),
            Err(e) => {
                failed.get_or_insert(e);
            }
        }
    }
    for name in &before.listeners {
        if let Err(e) = super::spawn_listener(name) {
            failed.get_or_insert(e);
        }
    }
    failed.map_or(Ok(()), Err)
}

/// The file that asks for the agent's app to be reopened once it's idle. Whoever takes it away
/// reopens it; starting its terminal takes it away too.
pub(crate) fn reopen_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.reopen")])
}

/// Whether the agent's terminal (`screen`, None when it isn't running) may be stopped now: the
/// agent is neither working nor asking its person something, and no one has pressed a key in it
/// for `QUIET` seconds. One that only waits for its usage isn't working: that may take hours, and
/// another model may end it.
fn idle(meta: &Meta, screen: Option<&str>, quiet: f64) -> bool {
    let waits = |s: &str| spent(meta, s).is_some_and(|out| out.waits());
    screen.is_some_and(|s| asking(s).is_none() && (!working(meta, s) || waits(s))) && quiet >= QUIET
}

/// Reopens the agent's app in its conversation if that was asked for and it's idle, with nothing
/// running in the background that reopening it stops: whether it did. The ask is taken away
/// first, so only one taker reopens it. One that ran out of usage hears so, to go on: what
/// changed may be the model it ran out of.
fn reopen_if_asked(meta: &Meta, screen: Option<&str>, quiet: f64) -> anyhow::Result<bool> {
    let ask = reopen_file(&meta.name);
    if !idle(meta, screen, quiet)
        || !ask.exists()
        || !Procs::look()
            .work(&meta.name, &folder(meta), Restart::Terminal)
            .is_empty()
        || std::fs::remove_file(ask).is_err()
    {
        return Ok(false);
    }
    let out = screen.and_then(|s| spent(meta, s));
    relaunch(meta, out.map(|_| OUT_LINE))?;
    Ok(true)
}

/// The listener's part: reopens the agent's app as [`reopen_if_asked`] does, as its terminal was
/// just seen (`sight`), and notes it in its log (`ears`). Whether it did, or tried.
pub(crate) fn reopen_seen(meta: &Meta, sight: &Sight, ears: &Ears) -> bool {
    let name = &meta.name;
    match reopen_if_asked(meta, sight.screen.as_deref(), sight.quiet) {
        Ok(false) => return false,
        Ok(true) => ears.note(&format!(
            "reopened {name}'s app in its conversation, with its settings as they are now"
        )),
        Err(e) => ears.note(&format!("couldn't reopen {name}'s app: {}", said(&e))),
    }
    true
}

/// Reopens the agent's app in its conversation, so it starts with its settings as they are now: at
/// once if it's idle (true), else its listener does once it is (false). None when its terminal
/// isn't running: it reads them when it starts.
pub(crate) fn reopen(meta: &Meta) -> anyhow::Result<Option<bool>> {
    let (screen, quiet) = look(&meta.name);
    if screen.is_none() {
        return Ok(None);
    }
    std::fs::write(reopen_file(&meta.name), "")?;
    reopen_if_asked(meta, screen.as_deref(), quiet).map(Some)
}

/// The agents whose terminals ran when the box's connections changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Reopened {
    /// Reopened in their conversations.
    pub(crate) now: Vec<String>,
    /// Mid-step, typed into, or with work in the background: their listeners reopen them once
    /// they're idle.
    pub(crate) later: Vec<String>,
    /// Not reopened, and why.
    pub(crate) failed: Vec<(String, String)>,
}

/// Reopens the app of every agent whose terminal runs, in its conversation, so it reads the box's
/// connections as they are now: those that are idle at once, the others once they are.
pub(crate) fn reopen_all() -> Reopened {
    let mut done = Reopened::default();
    for meta in agents() {
        match reopen(&meta) {
            Ok(None) => {}
            Ok(Some(true)) => done.now.push(meta.name),
            Ok(Some(false)) => done.later.push(meta.name),
            Err(e) => done.failed.push((meta.name, said(&e))),
        }
    }
    done
}
