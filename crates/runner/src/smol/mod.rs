//! The sandbox on smolvm instead of Docker: an option on Macs with Apple's chip
//! (`openherd switch smolvm`). smolvm (<https://github.com/smol-machines/smolvm>) runs small
//! virtual machines with macOS's own virtualization: no Docker, nothing running beside them, and
//! memory an agent doesn't use goes back to the Mac.
//!
//! The box and the gate are as they are with Docker, from the same image and with the same
//! rules. What differs is what holds them: each is a machine of its own ([`boxes`]), which macOS
//! keeps to its own files ([`machine`]). Commands in the box stay written as `docker exec …`
//! everywhere else: [`command`] has smolvm run them.

mod boxes;
mod check;
mod image;
mod limits;
mod machine;
mod moving;
mod program;
mod room;
mod switch;
mod way_out;

// Only where smolvm is an option, as `possible` says.
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod tests;

use std::time::{Duration, Instant};

use crate::fail::stop;
use crate::paths::path;
use crate::run::{BOX, sh};

pub(crate) use boxes::{
    down, made_from, mend, remove_sign_in, said, start, start_gate, start_sign_in,
};
pub(crate) use check::{blame, tried};
pub(crate) use image::{Built, build, built};
pub(crate) use limits::size;
pub(crate) use machine::running;
pub(crate) use program::{fetch, tidy};
pub(crate) use room::{left, remove_all, takes};
pub(crate) use switch::{Engine, fall_back, switch, why_not};
pub(crate) use way_out::way_out;

/// smolvm doesn't do here what the sandbox needs of it: why.
#[derive(Debug)]
pub(crate) struct Broken(String);

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Broken {}

/// Whether `error` says that smolvm doesn't work here, and not the internet, say.
pub(crate) fn broken(error: &anyhow::Error) -> bool {
    error.is::<Broken>()
}

thread_local! {
    /// What [`on`] says meanwhile, in [`as_if`].
    static AS_IF: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` as if the sandbox ran on smolvm, or (`smolvm` is false) on Docker: to get one ready
/// while it runs on the other.
pub(crate) fn as_if<T>(smolvm: bool, f: impl FnOnce() -> T) -> T {
    let before = AS_IF.replace(Some(smolvm));
    let out = f();
    AS_IF.set(before);
    out
}

/// Whether this computer can have the sandbox on smolvm.
const fn possible() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

/// Whether the sandbox runs on smolvm here: what the person chose, noted in the state folder.
pub(crate) fn on() -> bool {
    if let Some(smolvm) = AS_IF.get() {
        return smolvm;
    }
    std::fs::read_to_string(path(&["engine"])).is_ok_and(|e| e.trim() == "smolvm")
}

/// The command that runs `args` on this Mac, when they're smolvm's: `smolvm MACHINE …`, which
/// this module writes, or `docker exec …` while the sandbox runs on smolvm.
pub(crate) fn command(args: &[&str]) -> Option<Vec<String>> {
    match args {
        ["smolvm", name, rest @ ..] => Some(program::command(name, rest)),
        ["docker", "exec", rest @ ..] if on() => Some(program::exec(rest)),
        _ => None,
    }
}

/// Why the sandbox can't run on smolvm here, for the person, or None.
pub(crate) fn problem() -> Option<String> {
    if !program::installed() {
        return Some(
            "smolvm, which the sandbox runs on here, is missing: run `openherd switch smolvm`, \
             which fetches it."
                .into(),
        );
    }
    let asked = sh(&["smolvm", BOX, "status"]);
    let refused = asked.stderr.contains("not permitted");
    refused.then(|| {
        "openherd isn't allowed to use Docker here, or smolvm in its place. If an app runs this \
         command in a sandbox, run it outside that sandbox."
            .into()
    })
}

/// Waits up to a minute until `what` is ready.
fn wait_until(what: &str, ready: impl Fn() -> bool) -> anyhow::Result<()> {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready() {
        if Instant::now() > end {
            return Err(stop!("{what} didn't start within a minute."));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}
