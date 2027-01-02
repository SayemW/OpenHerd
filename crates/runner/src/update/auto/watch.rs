//! The listener that watches for updates: it looks for something newer, and starts OpenHerd's own
//! update when it's due.

use std::path::PathBuf;
use std::time::Duration;

use super::super::newer::{held, look_hourly, read, seen_file};
use super::super::{installed_in, program_in};
use super::{Due, due, facts, log};
use crate::fail::said;
use crate::listen;
use crate::paths::{base, now, path};

/// Seconds between a listener's looks at whether an update is due.
const EVERY: u64 = 60;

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
pub(super) fn watching() -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(&["update-watch.lock"]))?;
    file.lock()?;
    Ok(file)
}

/// A listener's thread: the hourly look for something newer, and each minute OpenHerd's own update
/// started when it's due, the sign-ins the person's own apps refreshed copied for the gate, and on
/// smolvm the gate started again if it was cut off.
/// One listener watches at a time; when it stops, another takes over. What it starts goes in its
/// log.
pub(crate) fn watch() {
    // On a file system without locks, each listener watches: `update.lock` still lets one update
    // run at a time.
    let _watching = watching();
    loop {
        look_hourly();
        if let Some(did) = start_if_due() {
            println!("{} {did}", listen::clock_time(now()));
        }
        if let Err(e) = crate::signin::copy_again() {
            let at = listen::clock_time(now());
            println!("{at} couldn't copy the sign-ins again: {}", said(&e));
        }
        if let Some(did) = mend() {
            println!("{} {did}", listen::clock_time(now()));
        }
        std::thread::sleep(Duration::from_secs(EVERY));
    }
}

/// Starts the gate again if it was cut off: what it did, if anything. Not while another program
/// has the sandbox, which starts both.
fn mend() -> Option<String> {
    if !crate::smol::on() {
        return None;
    }
    let _one = crate::lock::now("up.lock").ok()??;
    Some(match crate::smol::mend()? {
        Ok(()) => "started the gate again, which had stopped".into(),
        Err(e) => format!("couldn't start the gate again: {}", said(&e)),
    })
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
