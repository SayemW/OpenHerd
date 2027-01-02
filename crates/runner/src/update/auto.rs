//! OpenHerd updating itself, as Claude Code does: its update is fetched and installed in the
//! background, and goes in when it next starts. With a deadline, as Chrome's "relaunch required".
//!
//! A listener starts `openherd auto-update` on its own for each step (not as its child: the update
//! stops the listeners). It does that one step, if it's still due, and ends.
//!
//! * Fetch: once an hourly look (`newer`) finds a newer OpenHerd, it's fetched, checked against its
//!   SHA-256 sums, and put in place, once a day at most. The next step is the new one's: it finds the box older than
//!   itself, as after the installer ran again.
//! * Build: the box runs older files than this OpenHerd's, or the agents' apps are a week old: the
//!   new box is built, while the agents work on in the old one. One a day at most, noted before it
//!   starts, as the fetch is: whatever goes wrong, it doesn't start again that day.
//! * Swap: once every agent whose terminal runs is idle at the same moment (no step, no question,
//!   no key pressed, no work in the background), a listener starts it again, and it restarts the
//!   box from the new image under the agents, as `openherd update` does. Or a day after the new box
//!   was ready, all the same: each agent it cut off hears what was.
//! * One with an urgent fix goes by the hour where others go by the day (`urgent`).
//! * One at a time: it holds `update.lock`, as the hourly look and `openherd update` do. And none
//!   starts while an agent is being started (`join`, `open`).
//!
//! It tells the person what it updated, or that it failed and where its log is
//! (`log/update.log`), as a desktop notification. One that failed is tried again a day later, or an
//! hour with an urgent fix.
//! `openherd update --auto off` turns it off.

use std::path::PathBuf;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::newer::{DAY, News, Seen, box_rebuilt, hold, news, read, seen_file, write};
use super::urgent::pace;
use super::{installed_in, source};
use crate::fail::said;
use crate::paths::{now, path};
use crate::{listen, sandbox, ui};

pub(crate) use watch::watch;

/// What OpenHerd's own update has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    /// Nothing, now.
    Nothing,
    /// Fetch the newer OpenHerd.
    Fetch,
    /// Build the new box, while the agents work on.
    Build,
    /// Restart the box from the new one under the agents.
    Swap,
}

/// What the update goes by. Those that take a look at Docker or the box are asked only when they
/// decide.
struct Facts<'a> {
    /// Whether OpenHerd updates itself.
    on: bool,
    /// Now, in seconds since 1970.
    now: f64,
    /// Whether the box that runs lacks an urgent fix.
    urgent: bool,
    /// When it last began to fetch a newer OpenHerd.
    fetched: f64,
    /// When it last began to build a new box.
    tried: f64,
    /// When an update last failed.
    failed: f64,
    /// Whether another look or update runs, or an agent is being started.
    busy: bool,
    /// When OpenHerd's own update got the new box ready, if it did.
    ready: f64,
    /// Since when Docker built the new box that waits to go in, if one of the OpenHerd installed
    /// does.
    waiting: &'a dyn Fn() -> Option<f64>,
    /// The newer OpenHerd than the one installed, if there's one: with an urgent fix or not.
    newer: &'a dyn Fn() -> Option<News>,
    /// Whether the box that runs is older than the OpenHerd installed, or its apps are old.
    old: &'a dyn Fn() -> bool,
    /// Whether every agent whose terminal runs is idle.
    idle: &'a dyn Fn() -> bool,
}

/// What's due, by `facts`.
fn due(facts: &Facts<'_>) -> Due {
    let pace = pace(facts.urgent);
    let since_last = |step: f64| facts.now - step;
    if !facts.on || facts.busy || since_last(facts.failed) < pace {
        return Due::Nothing;
    }
    // A box that waits lacks the urgent fix too: that's fetched first.
    let fetch = since_last(facts.fetched) >= pace;
    if fetch && facts.urgent && (facts.newer)() == Some(News::Urgent) {
        return Due::Fetch;
    }
    if let Some(built) = (facts.waiting)() {
        let swap = since_last(since(facts.ready, built)) >= pace || (facts.idle)();
        return if swap { Due::Swap } else { Due::Nothing };
    }
    if since_last(facts.fetched) >= DAY && (facts.newer)().is_some() {
        Due::Fetch
    } else if since_last(facts.tried) >= pace && (facts.old)() {
        Due::Build
    } else {
        Due::Nothing
    }
}

/// Since when the new box has waited to go in: since OpenHerd's own update got it `ready`, or, for
/// one built otherwise, since Docker `built` it.
fn since(ready: f64, built: f64) -> f64 {
    if ready > 0.0 { ready } else { built }
}

/// The newer OpenHerd the looks found, if they did.
fn newer_openherd() -> Option<News> {
    news().filter(|news| *news != News::OldApps)
}

/// Since when Docker built the new box that waits to go in, if one from this OpenHerd's files does:
/// one from older files would be built again first.
fn waiting() -> Option<f64> {
    sandbox::waiting_since().filter(|_| sandbox::built_from_these())
}

/// Whether the box was built from older files than this OpenHerd's, or its apps are a week old.
fn old_box() -> bool {
    news() == Some(News::OldApps) || sandbox::outdated()
}

/// What the update goes by now: `seen`, and whether another look or update holds the lock.
fn facts(seen: &Seen, others: bool) -> Facts<'static> {
    Facts {
        on: on(),
        now: now(),
        urgent: seen.urgent,
        fetched: seen.fetched,
        tried: seen.tried,
        failed: seen.failed,
        ready: seen.ready,
        busy: others || listen::any_marked(),
        waiting: &waiting,
        newer: &newer_openherd,
        old: &old_box,
        idle: &listen::all_idle,
    }
}

/// The file that says OpenHerd doesn't update itself.
fn off_file() -> PathBuf {
    path(&["update.off"])
}

/// Whether OpenHerd updates itself: unless `openherd update --auto off` turned that off.
pub(crate) fn on() -> bool {
    !off_file().exists()
}

/// `openherd update --auto on|off`.
pub(crate) fn set(on: bool) -> anyhow::Result<()> {
    if on {
        match std::fs::remove_file(off_file()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => ui::say(
                "OpenHerd updates itself: it gets each update ready while your agents work, and \
                 puts it in once they're all idle.",
            ),
        }
    } else {
        std::fs::write(off_file(), "")?;
        ui::say(
            "OpenHerd no longer updates itself: you're told when there's something newer, and \
             openherd update gets it.",
        );
    }
    Ok(())
}

/// What `openherd status` says of OpenHerd's own update: that it's off, that a new box waits to
/// go in, or that the box is still the one before, as after the installer ran again.
pub(crate) fn status() -> Option<String> {
    if !on() {
        return Some("Updates: automatic updates are off (openherd update --auto on)".into());
    }
    let seen = read(&seen_file());
    let Some(built) = sandbox::waiting_since() else {
        return sandbox::outdated().then(|| box_before(seen.urgent));
    };
    let until = since(seen.ready, built) + pace(seen.urgent);
    // Whole hours are all that's shown.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let hours = ((until - now()) / 3600.0).ceil().max(0.0) as u64;
    Some(format!(
        "Updates: a new box is ready. It goes in once every agent is idle, within {hours} h at \
         the latest"
    ))
}

/// Said while the box that runs was built by an OpenHerd before this one, and no new one waits:
/// whether it lacks an `urgent` fix says when one goes in.
fn box_before(urgent: bool) -> String {
    let when = if urgent {
        "It lacks an urgent fix, and gets it by itself within a few hours."
    } else {
        "It's updated by itself within a day or so, once they're all idle."
    };
    format!(
        "Updates: your agents still run in the box from the OpenHerd before this one. {when} To \
         do it now: openherd update"
    )
}

/// OpenHerd's own update's log.
fn log() -> PathBuf {
    path(&["log", "update.log"])
}

/// This moment, in UTC, for the log.
fn stamp() -> String {
    let at = OffsetDateTime::now_utc();
    let at = at.replace_nanosecond(0).unwrap_or(at);
    at.format(&Rfc3339).unwrap_or_default()
}

/// `openherd auto-update`, which a listener starts: takes the step that's due, asked once more
/// under the lock.
pub(crate) fn run() {
    ui::say(&format!("\n{} OpenHerd's own update", stamp()));
    let Some(_lock) = hold() else {
        ui::say("Another look or update runs: it does what's due.");
        return;
    };
    let file = seen_file();
    let mut seen = read(&file);
    let facts = facts(&seen, false);
    let due = due(&facts);
    let failure = match due {
        Due::Nothing => {
            ui::say("Nothing is due.");
            return;
        }
        Due::Fetch => {
            seen.fetched = facts.now;
            write(&file, &seen);
            fetch().err()
        }
        Due::Build => {
            seen.tried = facts.now;
            write(&file, &seen);
            build().err()
        }
        Due::Swap => put_in(&facts).err(),
    };
    if let Some(e) = failure {
        let mut seen = read(&file);
        // One with an urgent fix is tried each hour: the person hears of it once a day.
        let tell = now() - seen.failed >= DAY;
        seen.failed = now();
        write(&file, &seen);
        failed(due, &e, tell);
    }
}

/// Puts the newest OpenHerd in place, fetched and checked against its sums (one that doesn't match
/// isn't put in place). What the last look found may be older than what's installed.
fn fetch() -> anyhow::Result<()> {
    let new = installed_in().map(|dir| super::newer(&dir, &source(&dir)));
    ui::say(match new.transpose()?.flatten() {
        Some(_) => "The newer OpenHerd is in place. It builds the new box at the next look.",
        None => "Nothing is newer than what's installed.",
    });
    let file = seen_file();
    let mut seen = read(&file);
    seen.in_place();
    write(&file, &seen);
    Ok(())
}

/// Builds the new box while the agents work on in the old one, and notes that it's ready.
fn build() -> anyhow::Result<()> {
    sandbox::build(None, true)?;
    let file = seen_file();
    let mut seen = read(&file);
    seen.ready = now();
    write(&file, &seen);
    ui::say("The update is ready: it goes in once every agent is idle.");
    Ok(())
}

/// Puts the new box in, if every agent is idle or it waited long enough, by `facts`, and tells the
/// person what was updated.
fn put_in(facts: &Facts<'_>) -> anyhow::Result<()> {
    let waited = |built| facts.now - since(facts.ready, built) >= pace(facts.urgent);
    let anyway = (facts.waiting)().is_some_and(waited);
    match swap(anyway)? {
        Some(openherd) => listen::notify("OpenHerd", &updated(openherd)),
        None => ui::say("An agent isn't idle now: the new box waits."),
    }
    Ok(())
}

/// Puts the new box in: the box restarts from it under the agents, as `openherd update` restarts
/// it. Unless `anyway` (its deadline passed), only while no agent would be cut off, as seen once
/// more after their listeners stopped, just before the box goes down; and never while an agent is
/// being started. Whether it did, and if so whether OpenHerd itself was updated with it.
fn swap(anyway: bool) -> anyhow::Result<Option<bool>> {
    let openherd = sandbox::outdated();
    // An app added since the update was built: while the listeners still hear.
    sandbox::build(None, false)?;
    let _one = sandbox::hold()?;
    let before = listen::before_restart();
    if listen::any_marked() || !(anyway || before.all_idle()) {
        listen::after_restart(&before)?;
        return Ok(None);
    }
    ui::say("The new box goes in now.");
    sandbox::restart(&before)?;
    sandbox::prune();
    box_rebuilt();
    Ok(Some(openherd))
}

/// What the person is told once the update went in: whether OpenHerd itself was updated
/// (`openherd`), or only the agents' apps.
fn updated(openherd: bool) -> String {
    let what = if openherd {
        format!(
            "OpenHerd is updated to {}, with the newest agent apps.",
            crate::cli::VERSION
        )
    } else {
        "Your agents' apps are updated to their newest.".to_string()
    };
    format!("{what} Your agents carry on in their conversations.")
}

/// Says that the step `due` failed, in the log, and to the person if they're to hear it (`tell`):
/// where the log is, which says why.
fn failed(due: Due, e: &anyhow::Error, tell: bool) {
    ui::say(&said(e));
    if !tell {
        return;
    }
    let what = if due == Due::Swap {
        "Restarting the box with OpenHerd's update failed."
    } else {
        "OpenHerd couldn't get its update ready. The box runs as it was."
    };
    listen::notify(
        "OpenHerd",
        &format!(
            "{what} It's tried again by itself. Its log: {}",
            log().display()
        ),
    );
}

mod watch;

#[cfg(test)]
mod tests;
