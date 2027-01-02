//! OpenHerd updating itself, as Claude Code does: its update is fetched and installed in the
//! background, and goes in when it next starts. With a deadline, as Chrome's "relaunch required".
//!
//! A listener starts `openherd auto-update` on its own for each step (not as its child: the update
//! stops the listeners). It does that one step, if it's still due, and ends.
//!
//! * Fetch: once a day's look (`newer`) finds a newer OpenHerd, it's fetched, checked against its
//!   SHA-256 sums, and put in place. The next step is the new one's: it finds the box older than
//!   itself, as after the installer ran again.
//! * Build: the box runs older files than this OpenHerd's, or the agents' apps are a week old: the
//!   new box is built, while the agents work on in the old one. One a day at most, noted before it
//!   starts, as the fetch is: whatever goes wrong, it doesn't start again that day.
//! * Swap: once every agent whose terminal runs is idle at the same moment (no step, no question,
//!   no key pressed, no work in the background), a listener starts it again, and it restarts the
//!   box from the new image under the agents, as `openherd update` does. Or [`DEADLINE`] after the
//!   new box was ready, all the same: each agent it cut off hears what was.
//! * One at a time: it holds `update.lock`, as the daily look and `openherd update` do. And none
//!   starts while an agent is being started (`join`, `open`).
//!
//! It tells the person what it updated, or that it failed and where its log is
//! (`log/update.log`), as a desktop notification. One that failed is tried again the next day.
//! `openherd update --auto off` turns it off.

use std::path::PathBuf;
use std::time::Duration;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::newer::{DAY, News, Seen, box_rebuilt, held, hold, news, read, seen_file, write};
use super::{installed_in, program_in, source};
use crate::fail::said;
use crate::paths::{base, now, path};
use crate::{listen, sandbox, ui};

/// How long a new box waits for every agent to be idle at once before it goes in all the same.
/// An update OpenHerd's site marked as required would have a shorter one.
pub(crate) const DEADLINE: f64 = 24.0 * 60.0 * 60.0;
/// Said while the box that runs was built by an OpenHerd before this one, and no new one waits.
const BOX_BEFORE: &str = "Updates: your agents still run in the box from the OpenHerd before this \
     one. It's updated by itself within a day or so, once they're all idle. To do it now: openherd \
     update";
/// Seconds between a listener's looks at whether an update is due.
const EVERY: u64 = 60;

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
    /// Since when Docker built the new box that waits to go in, if one does.
    waiting: &'a dyn Fn() -> Option<f64>,
    /// Whether there's a newer OpenHerd than the one installed.
    newer: &'a dyn Fn() -> bool,
    /// Whether the box that runs is older than the OpenHerd installed, or its apps are old.
    old: &'a dyn Fn() -> bool,
    /// Whether every agent whose terminal runs is idle.
    idle: &'a dyn Fn() -> bool,
}

/// What's due, by `facts`.
fn due(facts: &Facts<'_>) -> Due {
    if !facts.on || facts.busy || facts.now - facts.failed < DAY {
        return Due::Nothing;
    }
    if let Some(built) = (facts.waiting)() {
        let swap = facts.now - since(facts.ready, built) >= DEADLINE || (facts.idle)();
        return if swap { Due::Swap } else { Due::Nothing };
    }
    if facts.now - facts.fetched >= DAY && (facts.newer)() {
        Due::Fetch
    } else if facts.now - facts.tried >= DAY && (facts.old)() {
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

/// Whether the looks found a newer OpenHerd.
fn newer_openherd() -> bool {
    news() == Some(News::Newer)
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
        fetched: seen.fetched,
        tried: seen.tried,
        failed: seen.failed,
        ready: seen.ready,
        busy: others || listen::any_marked(),
        waiting: &sandbox::waiting_since,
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
    let Some(built) = sandbox::waiting_since() else {
        return sandbox::outdated().then(|| BOX_BEFORE.to_string());
    };
    let since = since(read(&seen_file()).ready, built);
    // Whole hours are all that's shown.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let hours = ((since + DEADLINE - now()) / 3600.0).ceil().max(0.0) as u64;
    Some(format!(
        "Updates: a new box is ready. It goes in once every agent is idle, within {hours} h at \
         the latest"
    ))
}

/// OpenHerd's own update's log.
fn log() -> PathBuf {
    path(&["log", "update.log"])
}

/// The program an update runs: the one the installer put in place, which may be newer than this
/// one (on Linux this one's file is then gone), or this one when it came from elsewhere.
fn to_run() -> PathBuf {
    let installed = program_in(&base().join("runner"));
    match std::env::current_exe() {
        Ok(me) if me.is_file() && installed_in().is_none() => me,
        _ => installed,
    }
}

/// The lock the listener that watches for updates holds: one at a time, so several don't start
/// the same update. Taken once it's free, and held until the listener stops.
fn watching() -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(&["update-watch.lock"]))?;
    file.lock()?;
    Ok(file)
}

/// A listener's thread: the daily look for something newer, and each minute OpenHerd's own update
/// started when it's due, and the sign-ins the person's own apps refreshed copied for the gate.
/// One listener watches at a time; when it stops, another takes over. What it starts goes in its
/// log.
pub(crate) fn watch() {
    // On a file system without locks, each listener watches: `update.lock` still lets one update
    // run at a time.
    let _watching = watching();
    loop {
        super::newer::look_daily();
        if let Some(did) = start_if_due() {
            println!("{} {did}", listen::clock_time(now()));
        }
        if let Err(e) = crate::signin::copy_again() {
            let at = listen::clock_time(now());
            println!(
                "{at} couldn't copy the sign-ins again: {}",
                crate::fail::said(&e)
            );
        }
        std::thread::sleep(Duration::from_secs(EVERY));
    }
}

/// Starts `openherd auto-update` on its own when an update is due: what it did, if anything.
fn start_if_due() -> Option<String> {
    let due = due(&facts(&read(&seen_file()), held()));
    let what = match due {
        Due::Nothing => return None,
        Due::Fetch => "fetch the newer one",
        Due::Build => "build the new box",
        Due::Swap => "put the new box in",
    };
    Some(
        match listen::start_detached(&log(), &to_run(), &["auto-update"]) {
            Ok(mut child) => {
                // Waited for, so it leaves nothing behind once it ends.
                std::thread::spawn(move || child.wait());
                format!(
                    "started OpenHerd's own update, to {what}; its log: {}",
                    log().display()
                )
            }
            Err(e) => format!("couldn't start OpenHerd's own update: {e}"),
        },
    )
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
        Due::Swap => put_in(facts.ready, facts.now).err(),
    };
    if let Some(e) = failure {
        let mut seen = read(&file);
        seen.failed = now();
        write(&file, &seen);
        failed(due, &e);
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

/// Puts the new box in, if every agent is idle or its deadline passed (by when it was `ready`, if
/// OpenHerd's own update got it so), and tells the person what was updated.
fn put_in(ready: f64, now: f64) -> anyhow::Result<()> {
    let anyway =
        sandbox::waiting_since().is_some_and(|built| now - since(ready, built) >= DEADLINE);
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

/// Tells the person, once, that the step `due` failed, and where its log is, which says why.
fn failed(due: Due, e: &anyhow::Error) {
    ui::say(&said(e));
    let what = if due == Due::Swap {
        "Restarting the box with OpenHerd's update failed."
    } else {
        "OpenHerd couldn't get its update ready. The box runs as it was."
    };
    listen::notify(
        "OpenHerd",
        &format!(
            "{what} It's tried again tomorrow. Its log: {}",
            log().display()
        ),
    );
}

#[cfg(test)]
mod tests;
