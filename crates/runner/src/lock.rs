//! Locks between the `openherd` programs on this computer: a file in the state folder that one
//! holds locked, and that's free again once it ends, however it ends.

use std::fs::{File, TryLockError};

use crate::paths::path;

/// The lock `name`, not held yet.
fn open(name: &str) -> std::io::Result<File> {
    std::fs::create_dir_all(crate::paths::state())?;
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(&[name]))
}

/// The lock `name`, held until it's dropped; None while another program holds it. On a file system
/// without locks, each gets it.
pub(crate) fn now(name: &str) -> std::io::Result<Option<File>> {
    let lock = open(name)?;
    let held = matches!(lock.try_lock(), Err(TryLockError::WouldBlock));
    Ok((!held).then_some(lock))
}

/// The lock `name`, held until it's dropped, once no other program holds it: `waits` says so if
/// one does.
pub(crate) fn wait(name: &str, waits: impl FnOnce()) -> std::io::Result<File> {
    if let Some(lock) = now(name)? {
        return Ok(lock);
    }
    waits();
    let lock = open(name)?;
    let _ = lock.lock(); // a file system without locks: go on
    Ok(lock)
}
