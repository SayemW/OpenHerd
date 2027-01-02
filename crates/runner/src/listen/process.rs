//! The listener's process: started on its own, so it outlives the window that started it, and
//! known by its pid file (`agents/NAME.pid`) and its heartbeat (`agents/NAME.alive`). While it
//! runs it holds `agents/NAME.lock`: one listener to an agent.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::clock;
use crate::fail::stop;
use crate::paths::{path, state};

/// Seconds a listener's heartbeat stays fresh: it beats every few.
const FRESH: f64 = 20.0;

/// Says the listener runs: it writes this every few seconds, whole, so a reader never finds it
/// half written.
pub(crate) fn beat(name: &str) {
    let file = path(&["agents", &format!("{name}.alive")]);
    let mut part = file.as_os_str().to_owned();
    part.push(format!(".{}", std::process::id()));
    if std::fs::write(&part, clock::now().to_string()).is_ok()
        && std::fs::rename(&part, &file).is_err()
    {
        // Held open on Windows, say: the next beat.
        let _ = std::fs::remove_file(&part);
    }
}

/// The agent's lock: its listener holds it while it runs.
pub(crate) fn lock_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.lock")])
}

/// Makes this program the agent's listener while the file returned stays open: it holds the
/// agent's lock, and writes its pid and first heartbeat. None when another listener holds it.
pub(crate) fn hold(name: &str) -> anyhow::Result<Option<File>> {
    std::fs::create_dir_all(path(&["agents"]))?;
    let Some(lock) = take(&lock_file(name))? else {
        return Ok(None);
    };
    std::fs::write(
        path(&["agents", &format!("{name}.pid")]),
        std::process::id().to_string(),
    )?;
    beat(name);
    Ok(Some(lock))
}

/// Locks `file` for this program, while what's returned stays open: the lock goes with the
/// program, however it ends. None when another holds it.
pub(super) fn take(file: &Path) -> std::io::Result<Option<File>> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file)?;
    // Looking whether it's held ([`held`]) holds it a moment.
    let mut tries = 0;
    loop {
        match lock.try_lock() {
            // A file system without locks: each gets it.
            Ok(()) | Err(TryLockError::Error(_)) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) if tries < 10 => tries += 1,
            Err(TryLockError::WouldBlock) => return Ok(None),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a program holds `file` locked.
pub(super) fn held(file: &Path) -> bool {
    File::open(file).is_ok_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)))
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
pub(crate) fn spawn_with(name: &str, runner: &Path) -> anyhow::Result<u32> {
    if let Some(pid) = listener_pid(name) {
        return Ok(pid);
    }
    Command::new(runner)
        .args(["detach-listener", "--name", name])
        .stdin(Stdio::null())
        .env("OPENHERD_RUN_HOME", state())
        .status()?;
    listener_pid(name).ok_or_else(|| {
        stop!(
            "The listener for {name} didn't start. Its log: {}",
            listen_log(name).display()
        )
    })
}

/// The agent's listener's log.
pub(crate) fn listen_log(name: &str) -> PathBuf {
    path(&["log", &format!("{name}-listen.log")])
}

/// Starts `program` with `args` on its own, as the agent's listener is, or OpenHerd's own update:
/// in a process group of its own (on Windows, detached from this console), writing to `file`
/// (started again past `LOG_MOST`, the one before kept).
pub(crate) fn start_detached(file: &Path, program: &Path, args: &[&str]) -> anyhow::Result<Child> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::paths::rotate(file, crate::paths::LOG_MOST);
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    its_own_environment(&mut cmd);
    on_its_own(&mut cmd);
    Ok(cmd.spawn()?)
}

/// What the program `cmd` starts gets of this one's environment: all but that an update handed
/// over to this one, which holds for this one only. A listener that an update started again would
/// hand it on to each update it starts, and those build the box again, every minute.
pub(super) fn its_own_environment(cmd: &mut Command) {
    cmd.env("OPENHERD_RUN_HOME", state())
        .env_remove(crate::update::UPDATED);
}

/// Makes the program `cmd` starts its own: in a process group of its own.
#[cfg(unix)]
fn on_its_own(cmd: &mut Command) {
    std::os::unix::process::CommandExt::process_group(cmd, 0);
}

/// Makes the program `cmd` starts its own: with a console of its own that never shows, so it
/// outlives this one and the programs it runs (docker, powershell) open no windows; in a process
/// group of its own.
#[cfg(windows)]
pub(crate) fn on_its_own(cmd: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    std::os::windows::process::CommandExt::creation_flags(
        cmd,
        CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
    );
}

/// The go-between: starts the listener on its own (`listen --name NAME`, this same program), and
/// ends once it runs, or ended: another runs, or it couldn't start (its log says why).
pub(crate) fn detach_listener(name: &str) -> anyhow::Result<()> {
    let runner = std::env::current_exe()?;
    let mut child = start_detached(&listen_log(name), &runner, &["listen", "--name", name])?;
    for _ in 0..200 {
        if listener_pid(name).is_some() || child.try_wait()?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Forgets the listener's pid and heartbeat files.
pub(crate) fn forget_files(name: &str) {
    for file in [format!("{name}.pid"), format!("{name}.alive")] {
        let _ = std::fs::remove_file(path(&["agents", &file]));
    }
}

/// Stops the agent's listener, if it runs: its pid. Its files go once it has ended.
pub(crate) fn halt_listener(name: &str) -> anyhow::Result<Option<u32>> {
    let Some(pid) = listener_pid(name) else {
        forget_files(name);
        return Ok(None);
    };
    let id = pid.to_string();
    if cfg!(windows) {
        // Windows soon gives a pid to another program: only the held lock says it's the listener.
        if held(&lock_file(name)) {
            crate::run::sh(&["taskkill", "/F", "/PID", &id]);
        }
    } else {
        crate::run::sh(&["kill", "-TERM", &id]);
    }
    // One started before the lock holds none: it's taken at its word.
    let ended = (0..30).any(|_| {
        let ended = !held(&lock_file(name));
        if !ended {
            std::thread::sleep(Duration::from_millis(100));
        }
        ended
    });
    if !ended {
        return Err(stop!(
            "The listener for {name} (pid {pid}) is still running."
        ));
    }
    forget_files(name);
    Ok(Some(pid))
}
