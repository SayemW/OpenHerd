//! Whether the box does what agents need of it, tried each time it starts: a fault in smolvm
//! then shows before an agent meets it, and the sandbox goes back to Docker.

use crate::fail::{said, stop};
use crate::run::{in_box, last_chars, sh};

use super::Broken;

/// What agents' work rests on: files that are written, moved and read back whole, in their home
/// and their folders; locks and shared memory (SQLite's); Git, Node and Python; a terminal (tmux);
/// root with `sudo`; and that programs can be installed, as a system package and with npm. It
/// reaches nothing outside the box, and ends with the name of what failed.
const CHECK: &str = include_str!("check.sh");

/// Tries all that in the box, and stops with what failed.
pub(crate) fn tried() -> anyhow::Result<()> {
    // It takes a few seconds: what hangs has failed.
    let out = in_box(&["timeout", "300", "bash", "-c", CHECK], None);
    if out.ok() {
        return Ok(());
    }
    // What failed comes first: `openherd doctor` shows that line.
    Err(stop!(
        "{}\n{}",
        out.stdout.trim(),
        last_chars(&out.stderr, 400)
    ))
}

/// Why the box didn't get ready: smolvm, unless this Mac itself doesn't reach `site` (at
/// `health`), which the box then can't either.
pub(crate) fn blame(why: anyhow::Error, health: &str) -> anyhow::Error {
    let here = sh(&["curl", "-fsS", "-m", "10", "-o", "/dev/null", health]);
    if here.ok() {
        anyhow::Error::new(Broken(said(&why)))
    } else {
        why
    }
}
