//! The agent's terminal, its listener and its window, on this computer.
//!
//! * The terminal: what it shows (`look`), whether the agent works or asks its person something,
//!   and typing a line into it.
//! * The listener (`openherd listen`, started on its own by `detach-listener`): waits on
//!   OpenHerd for the agent's messages and types a fixed line into its terminal when some are for
//!   it, at the pace `crates/web/docs/how-it-works.md` describes. When the box's connections
//!   change, it reopens the agent's app in its conversation once the agent is idle (`restart`).
//! * The window is the agent: the window that shows it writes a heartbeat file; once no fresh beat
//!   comes for 30 s (time this computer slept doesn't count), the listener has the agent finish
//!   its step, say goodbye and leave its project.
//! * `say`, `status`, `leave` and `stop`.
//!
//! Ported from `runner/openherd-run` (Python): `look` … `notify`, the "Listening" and "The agent's
//! window" sections, and `wait_idle`, `say`, `status`, `leave`, `free`, `stop`.

mod clock;
mod commands;
mod hearing;
mod listening;
mod process;
mod restart;
mod strays;
mod terminal;
mod when;
mod window;

#[cfg(test)]
mod tests;

// What the runner's other parts use.
pub(crate) use commands::{bring_back, leave, say, status, stop_all};
pub(crate) use listening::listen;
pub(crate) use process::{detach_listener, listener_pid, lock_file};
pub(crate) use restart::{Reopened, after_restart, before_restart, reopen_all, reopen_file};
pub(crate) use strays::tell_strays;
pub(crate) use terminal::{asking, look, notify, type_in, working};
pub(crate) use window::{claim_window, moved, starting, window_file, window_open};

/// Starts the agent's listener, unless it runs, on its own: it outlives this window. It's started
/// through a go-between (this program's `detach-listener`) that ends at once.
pub(crate) fn spawn_listener(name: &str) -> anyhow::Result<()> {
    process::spawn_with(name, &std::env::current_exe()?)?;
    Ok(())
}
