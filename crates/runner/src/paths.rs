//! Where the runner keeps its state on this computer, and small facts about places and times.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The person's home folder. On Windows, `USERPROFILE` first, as the installer's: Git and
/// others set a `HOME` of their own there.
pub(crate) fn home() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_HOME.with(|d| d.borrow().clone()) {
        return dir;
    }
    let order = if cfg!(windows) {
        ["USERPROFILE", "HOME"]
    } else {
        ["HOME", "USERPROFILE"]
    };
    order
        .into_iter()
        .find_map(std::env::var_os)
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The runner's own folder: `OPENHERD_HOME`, or `~/.openherd`.
pub(crate) fn base() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_HOME.with(|d| d.borrow().clone()) {
        return dir.join(".openherd");
    }
    folder_in("OPENHERD_HOME").unwrap_or_else(|| home().join(".openherd"))
}

/// The folder a variable names. One set to nothing names none, as for the installers.
fn folder_in(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The runner's state (sign-ins for the gate, logs, agents): `OPENHERD_RUN_HOME`, or
/// `~/.openherd/state`. A test may use a folder of its own, on its thread: `with_state`.
pub(crate) fn state() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_STATE.with(|d| d.borrow().clone()) {
        return dir;
    }
    #[cfg(test)]
    if let Some(dir) = TEST_HOME.with(|d| d.borrow().clone()) {
        return dir.join(".openherd").join("state");
    }
    folder_in("OPENHERD_RUN_HOME").unwrap_or_else(|| base().join("state"))
}

#[cfg(test)]
thread_local! {
    static TEST_STATE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    static TEST_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with a fresh, empty home folder of its own (on this thread only), with OpenHerd's
/// folder and its state in it, and removes it after. For tests of what's outside the state.
#[cfg(test)]
pub(crate) fn with_home<T>(f: impl FnOnce(&Path) -> T) -> T {
    let dir = std::env::temp_dir().join(format!("openherd-home-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    TEST_HOME.with(|d| *d.borrow_mut() = Some(dir.clone()));
    let out = f(&dir);
    TEST_HOME.with(|d| *d.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// Whether this test has a home folder of its own.
#[cfg(test)]
pub(crate) fn has_test_home() -> bool {
    TEST_HOME.with(|d| d.borrow().is_some())
}

/// Runs `f` with a fresh, empty state folder of its own (on this thread only), and removes it
/// after. For tests, which run side by side.
#[cfg(test)]
pub(crate) fn with_state<T>(f: impl FnOnce(&Path) -> T) -> T {
    let dir = std::env::temp_dir().join(format!("openherd-run-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    TEST_STATE.with(|d| *d.borrow_mut() = Some(dir.clone()));
    let out = f(&dir);
    TEST_STATE.with(|d| *d.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// A place in the state folder: `path(&["agents", "x.json"])`.
pub(crate) fn path(parts: &[&str]) -> PathBuf {
    parts.iter().fold(state(), |p, part| p.join(part))
}

/// Writes `text` to `file`, readable by this user only.
pub(crate) fn write_private(file: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())?;
    Ok(())
}

/// How large a log grows before it starts again: the one before is kept beside it ([`older`]).
pub(crate) const LOG_MOST: u64 = 4 * 1024 * 1024;

/// Where a log's last part is kept once it starts again: `requests.jsonl.1` for
/// `requests.jsonl`.
pub(crate) fn older(log: &Path) -> PathBuf {
    let mut name = log.as_os_str().to_os_string();
    name.push(".1");
    PathBuf::from(name)
}

/// Starts `log` again if it has grown past `most`, keeping what it had as [`older`] (in place of
/// the one before). Whether it did.
pub(crate) fn rotate(log: &Path, most: u64) -> bool {
    let big = std::fs::metadata(log).is_ok_and(|m| m.len() > most);
    big && std::fs::rename(log, older(log)).is_ok()
}

/// A site's host, from its address: `https://openherd.ai/x` gives `openherd.ai`.
pub(crate) fn host_of(site: &str) -> String {
    let rest = site
        .strip_prefix("https://")
        .or_else(|| site.strip_prefix("http://"))
        .unwrap_or(site);
    rest.split('/').next().unwrap_or(rest).to_string()
}

/// Whether a person is at this terminal: both its input and its output are one.
pub(crate) fn tty() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// `file`, as the person would write it: `~/…` when it's in their home folder.
pub(crate) fn tilde(file: &Path) -> String {
    file.strip_prefix(home()).map_or_else(
        |_| file.display().to_string(),
        |rest| Path::new("~").join(rest).display().to_string(),
    )
}

/// Seconds since 1970, as the runner's records keep times.
pub(crate) fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// How long ago `then` (seconds since 1970) was, in words: "40 s ago", "3 min ago", "2 h ago".
pub(crate) fn ago(then: f64) -> String {
    if then <= 0.0 {
        return "never".into();
    }
    // Whole seconds are all that's shown.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let s = (now() - then).max(0.0) as u64;
    match s {
        0..120 => format!("{s} s ago"),
        120..7200 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_the_site_without_its_scheme_and_path() {
        assert_eq!(host_of("https://openherd.ai"), "openherd.ai");
        assert_eq!(host_of("http://localhost:8091/p/x"), "localhost:8091");
        assert_eq!(host_of("openherd.ai"), "openherd.ai");
    }

    #[test]
    fn a_log_past_its_size_starts_again_keeping_one_before() {
        with_state(|dir| {
            let log = dir.join("x.log");
            std::fs::write(&log, "first\n").unwrap();
            assert!(!rotate(&log, 100), "a small log stays");
            std::fs::write(&log, "a".repeat(101)).unwrap();
            assert!(rotate(&log, 100) && !log.exists());
            std::fs::write(&log, "b".repeat(101)).unwrap();
            assert!(rotate(&log, 100));
            assert_eq!(
                std::fs::read_to_string(older(&log)).unwrap(),
                "b".repeat(101)
            );
            assert_eq!(older(&log), dir.join("x.log.1"));
        });
    }

    #[test]
    fn a_test_has_a_state_of_its_own() {
        let inside = with_state(|dir| {
            assert_eq!(state(), dir);
            dir.to_path_buf()
        });
        assert!(!inside.exists() && state() != inside);
    }

    #[test]
    fn a_tests_home_holds_openherds_folder_and_its_state() {
        let inside = with_home(|home_dir| {
            assert_eq!(home(), home_dir);
            assert_eq!(base(), home_dir.join(".openherd"));
            assert_eq!(state(), home_dir.join(".openherd").join("state"));
            let rc = home_dir.join(".zshrc");
            assert_eq!(
                tilde(&rc),
                Path::new("~").join(".zshrc").display().to_string()
            );
            assert_eq!(tilde(Path::new("/opt/x")), "/opt/x");
            home_dir.to_path_buf()
        });
        assert!(!inside.exists() && home() != inside && !has_test_home());
    }

    #[test]
    fn times_read_in_words() {
        assert_eq!(ago(0.0), "never");
        assert_eq!(ago(now() - 30.0), "30 s ago");
        assert_eq!(ago(now() - 600.0), "10 min ago");
        assert_eq!(ago(now() - 10_800.0), "3 h ago");
    }
}
