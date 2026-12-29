//! The agents' terminals, their listeners and the windows that show them, on this computer.
//!
//! * The terminal: what it shows (`look`), whether the agent works or asks its person something,
//!   whether its app's usage has run out (`spent`), and typing a line into it.
//! * The listener (`openherd listen`, started on its own by `detach-listener`): waits on
//!   OpenHerd for the agent's messages and types a fixed line into its terminal when some are for
//!   it, at the pace `crates/web/docs/how-it-works.md` describes. When the box's connections
//!   change, it reopens the agent's app in its conversation once the agent is idle (`restart`),
//!   background work included (`work`). And each minute it looks whether OpenHerd's own update
//!   is due (`crate::update`).
//! * A window is only a view of the agents here (`here`): they work on once it's closed, which
//!   its person hears (`closing`).
//! * `say` and `press` (`saying`), `status`, `leave` and `stop`.
//! * What an agent asks its person (`asked`), and the wait of the person's own app until its agent
//!   needs it (`waiting`), which wakes that app, Codex included (`codex`).
//!
//! Ported from `runner/openherd-run` (Python): `look` … `notify`, the "Listening" and "The agent's
//! window" sections, and `wait_idle`, `say`, `status`, `leave`, `free` (now `goodbye::ready`), `stop`.

mod asked;
mod back;
mod clock;
mod closing;
mod codex;
mod commands;
mod goodbye;
mod hearing;
mod here;
mod kept;
mod listening;
mod mark;
mod parting;
mod process;
mod restart;
mod saying;
mod spent;
mod strays;
mod terminal;
mod waiting;
mod when;
mod work;

#[cfg(test)]
mod tests;

// What the runner's other parts use.
pub(crate) use asked::ask;
pub(crate) use closing::{Ending, tell_if_closed, works_on};
pub(crate) use commands::{bring_back, leave, logs, status, stop_all, take_off};
pub(crate) use here::here;
pub(crate) use kept::usage_file;
pub(crate) use listening::listen;
pub(crate) use mark::{any_marked, mark};
pub(crate) use parting::{ask_to_leave, leave_file};
#[cfg(windows)]
pub(crate) use process::on_its_own;
pub(crate) use process::{detach_listener, listener_pid, lock_file, start_detached};
pub(crate) use restart::{
    Before, Reopened, after_restart, all_idle, before_restart, reopen, reopen_all, reopen_file,
};
pub(crate) use saying::{press, say, show_start};
pub(crate) use spent::spent_agents;
pub(crate) use strays::mend;
pub(crate) use terminal::{look, notify, type_in};
pub(crate) use waiting::{told_file, wait};
pub(crate) use when::{clock_time, parse_when};

/// Starts the agent's listener, unless it runs, on its own: it outlives this window. It's started
/// through a go-between (this program's `detach-listener`) that ends at once.
pub(crate) fn spawn_listener(name: &str) -> anyhow::Result<()> {
    process::spawn_with(name, &std::env::current_exe()?)?;
    Ok(())
}
