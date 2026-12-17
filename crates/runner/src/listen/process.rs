//! The listener's process: started on its own, so it outlives the window that started it, and
//! known by its pid file (`agents/NAME.pid`) and its heartbeat (`agents/NAME.alive`).

use std::path::Path;
use std::process::{Child, Command, Stdio};

use super::clock;
use crate::paths::{path, state};

/// Seconds a listener's heartbeat stays fresh: it beats every few.
const FRESH: f64 = 20.0;

/// Says the listener runs: it writes this every few seconds.
pub(crate) fn beat(name: &str) {
    let _ = std::fs::write(
        path(&["agents", &format!("{name}.alive")]),
        clock::now().to_string(),
    );
}

/// The listener's process id while it runs: its heartbeat is fresh.
pub(crate) fn listener_pid(name: &str) -> Option<u32> {
    let read = |file: &str| std::fs::read_to_string(path(&["agents", file])).ok();
    let pid: u32 = read(&format!("{name}.pid"))?.trim().parse().ok()?;
    let alive: f64 = read(&format!("{name}.alive"))?.trim().parse().ok()?;
    (clock::now() - alive < FRESH).then_some(pid)
}

/// Starts the agent's listener, unless it runs: its pid. It's started by a go-between that ends at
/// once, `runner detach-listener`, so it's no child of this runner: a terminal that ends a closed
/// window's programs, their children too (a session of their own isn't enough for some), leaves
/// the listener running.
pub(crate) fn spawn_with(name: &str, runner: &Path) -> anyhow::Result<Option<u32>> {
    if let Some(pid) = listener_pid(name) {
        return Ok(Some(pid));
    }
    Command::new(runner)
        .args(["detach-listener", "--name", name])
        .stdin(Stdio::null())
        .env("OPENHERD_RUN_HOME", state())
        .status()?;
    Ok(listener_pid(name))
}

/// Starts `program` with `args` on its own, as the agent's listener: in a process group of its
/// own (on Windows, detached from this console), writing to `log/NAME-listen.log`. Its pid is
/// written down and its first heartbeat with it.
pub(crate) fn start_detached(name: &str, program: &Path, args: &[&str]) -> anyhow::Result<Child> {
    std::fs::create_dir_all(path(&["log"]))?;
    std::fs::create_dir_all(path(&["agents"]))?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path(&["log", &format!("{name}-listen.log")]))?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log))
        .env("OPENHERD_RUN_HOME", state());
    on_its_own(&mut cmd);
    let child = cmd.spawn()?;
    std::fs::write(
        path(&["agents", &format!("{name}.pid")]),
        child.id().to_string(),
    )?;
    beat(name);
    Ok(child)
}

/// Makes the program `cmd` starts its own: in a process group of its own.
#[cfg(unix)]
fn on_its_own(cmd: &mut Command) {
    std::os::unix::process::CommandExt::process_group(cmd, 0);
}

/// Makes the program `cmd` starts its own: detached from this console, in a process group of its
/// own.
#[cfg(windows)]
fn on_its_own(cmd: &mut Command) {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    std::os::windows::process::CommandExt::creation_flags(
        cmd,
        DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
    );
}

/// The go-between: starts the listener on its own (`listen --name NAME`, this same program), and
/// ends.
pub(crate) fn detach_listener(name: &str) -> anyhow::Result<()> {
    let runner = std::env::current_exe()?;
    start_detached(name, &runner, &["listen", "--name", name])?;
    Ok(())
}

/// Forgets the listener's pid and heartbeat files.
pub(crate) fn forget_files(name: &str) {
    for file in [format!("{name}.pid"), format!("{name}.alive")] {
        let _ = std::fs::remove_file(path(&["agents", &file]));
    }
}

/// Stops the agent's listener, if it runs: its pid.
pub(crate) fn halt_listener(name: &str) -> Option<u32> {
    let pid = listener_pid(name);
    forget_files(name);
    if let Some(pid) = pid {
        let pid = pid.to_string();
        if cfg!(windows) {
            crate::run::sh(&["taskkill", "/F", "/PID", &pid]);
        } else {
            crate::run::sh(&["kill", "-TERM", &pid]);
        }
    }
    pid
}
