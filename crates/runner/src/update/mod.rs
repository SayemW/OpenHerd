//! `openherd update`: the newest OpenHerd from where the installer fetched it (its files, checked
//! against their SHA-256 sums), then the box rebuilt with the newest agent apps. Telling the
//! person when there's something newer (`newer`), and OpenHerd updating itself (`auto`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::fail::stop;
use crate::paths::base;
use crate::run::hand_over;
use crate::{sandbox, ui};

mod auto;
mod newer;
mod urgent;

pub(crate) use auto::watch;
pub(crate) use auto::{on as auto_on, run as auto_update, set as set_auto, status as auto_status};
pub(crate) use newer::{CHANGES, held as running, news};

/// Where OpenHerd's files are when the installer didn't say.
const SOURCE: &str = "https://openherd.ai/run";
/// The file, beside the program, in which the installer wrote where it fetched it from.
const SOURCE_FILE: &str = "source";
/// Set for the new program this one hands over to, so it doesn't look for a newer one again: this
/// one holds the lock for it, and waits for it. For that one only: what it starts on its own
/// doesn't get it (`listen::start_detached`).
pub(crate) const UPDATED: &str = "OPENHERD_UPDATED";
/// The most a program may weigh, as fetched.
const MOST: u64 = 200 * 1024 * 1024;

/// This computer's kind of processor, as the site's files name it.
fn cpu() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Some("x86_64"),
        "aarch64" => Some("aarch64"),
        _ => None,
    }
}

/// The site's name for this program's build for this computer, and for the box's (Linux, on
/// the same kind of processor).
pub(crate) fn assets() -> Option<(String, String)> {
    let cpu = cpu()?;
    let system = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "linux" => "unknown-linux-musl",
        "windows" => "pc-windows-msvc.exe",
        _ => return None,
    };
    Some((
        format!("openherd-{cpu}-{system}"),
        format!("openherd-{cpu}-unknown-linux-musl"),
    ))
}

/// The SHA-256 sum `sums` (a `SHA256SUMS` file) gives for `asset`.
pub(crate) fn sum_for(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let sum = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == asset).then(|| sum.to_lowercase())
    })
}

/// A file's SHA-256 sum, in hex: empty when it can't be read.
pub(crate) fn sum_of(file: &Path) -> String {
    std::fs::read(file).map_or_else(|_| String::new(), |b| hex(&Sha256::digest(b)))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The folder the installer put this program in, or None when it came from elsewhere (a build
/// of one's own, say).
fn installed_in() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = me.parent()?.to_path_buf();
    let runner = base().join("runner").canonicalize().ok()?;
    (dir == runner).then_some(dir)
}

/// Where OpenHerd's files come from: where the installer fetched them, or `OPENHERD_RUN_SOURCE`.
/// Never a project's site: any link may name one.
fn source(dir: &Path) -> String {
    std::env::var("OPENHERD_RUN_SOURCE")
        .ok()
        .or_else(|| std::fs::read_to_string(dir.join(SOURCE_FILE)).ok())
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SOURCE.to_string())
}

/// Puts `bytes` in `dir` as `name`, at once: a program that's running keeps its old copy.
fn put_in_place(dir: &Path, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    let to = dir.join(name);
    let new = dir.join(format!("{name}.new"));
    std::fs::write(&new, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    }
    // Windows won't replace a program that's running, but lets it be renamed: to a name of its
    // own, as an older one may still run under the last one's.
    let old = dir.join(format!("{name}.{}.old", uuid::Uuid::new_v4()));
    let moved = cfg!(windows) && to.exists() && std::fs::rename(&to, &old).is_ok();
    if let Err(e) = std::fs::rename(&new, &to) {
        if moved {
            let _ = std::fs::rename(&old, &to);
        }
        let _ = std::fs::remove_file(&new);
        return Err(stop!("Couldn't put the new {name} in place: {e}"));
    }
    Ok(())
}

/// Removes the copies earlier updates set aside, those no program still runs.
fn clear_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().ends_with(".old") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Fetches `asset` from `source` and checks it against `sums`.
fn fetch(source: &str, asset: &str, sums: &str) -> anyhow::Result<Vec<u8>> {
    let want =
        sum_for(sums, asset).ok_or_else(|| stop!("{source} has no {asset}. Try again later."))?;
    let url = format!("{source}/bin/{asset}");
    let bytes = crate::web::get_bytes(&url, MOST, Duration::from_secs(300))
        .map_err(|e| stop!("Couldn't fetch {url}: {e}. Try again later."))?;
    if hex(&Sha256::digest(&bytes)) != want {
        return Err(stop!(
            "{asset} didn't match its SHA-256 sum: it wasn't put in place. Try again later."
        ));
    }
    Ok(bytes)
}

/// This program, in the folder the installer put it in.
fn program_in(dir: &Path) -> PathBuf {
    dir.join(if cfg!(windows) {
        "openherd.exe"
    } else {
        "openherd"
    })
}

/// The newest `SHA256SUMS`, from `source`.
fn newest_sums(source: &str, timeout: Duration) -> anyhow::Result<String> {
    let url = format!("{source}/bin/SHA256SUMS");
    let got = crate::web::get_text(&url, "text/plain", timeout)
        .map_err(|e| stop!("Couldn't reach {source} to look for a newer OpenHerd: {e}"))?;
    Ok(got.1)
}

/// Which of this program and the box's, in `dir`, differ from the newest (`sums`): this one,
/// and the box's. None when OpenHerd has no build for this computer.
fn differ(dir: &Path, sums: &str) -> Option<(bool, bool)> {
    let (mine, boxed) = assets()?;
    Some((
        sum_for(sums, &mine) != Some(sum_of(&program_in(dir))),
        sum_for(sums, &boxed) != Some(sum_of(&dir.join("openherd-box"))),
    ))
}

/// The newest OpenHerd, put in place of this one: the new program's path, or None when this one
/// is the newest.
fn newer(dir: &Path, source: &str) -> anyhow::Result<Option<PathBuf>> {
    let (mine, boxed) =
        assets().ok_or_else(|| stop!("OpenHerd has no build for this computer."))?;
    let sums = newest_sums(source, Duration::from_secs(60))?;
    newer::saw_sums(&sums);
    let program = program_in(dir);
    let (new_here, new_box) = differ(dir, &sums).unwrap_or((true, true));
    if !new_here && !new_box {
        return Ok(None);
    }
    // Both fetched and checked before either is put in place: never one from each build.
    let box_bytes = new_box.then(|| fetch(source, &boxed, &sums)).transpose()?;
    let bytes = new_here.then(|| fetch(source, &mine, &sums)).transpose()?;
    clear_old(dir);
    if let Some(b) = box_bytes {
        put_in_place(dir, "openherd-box", &b)?;
    }
    if let Some(b) = bytes {
        let name = program
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("openherd");
        put_in_place(dir, name, &b)?;
    }
    Ok(Some(program))
}

/// The lock one update at a time holds, for `openherd update`: at once, or once the update that
/// holds it is done.
fn lock_for_update() -> anyhow::Result<std::fs::File> {
    if let Some(lock) = newer::hold() {
        return Ok(lock);
    }
    ui::say(&format!(
        "An `openherd update` or `switch` runs now, or OpenHerd's own update (its log: {}). This \
         one starts once it's done…",
        crate::paths::path(&["log", "update.log"]).display()
    ));
    newer::wait_for_lock()
}

/// Keeps every update from starting for as long as it's held, once one that runs now is done: an
/// update starts the box again. None when there's no state here, so nothing updates itself.
pub(crate) fn hold_off() -> anyhow::Result<Option<std::fs::File>> {
    if !crate::paths::state().is_dir() {
        return Ok(None);
    }
    lock_for_update().map(Some)
}

/// `openherd update`.
pub(crate) fn update() -> anyhow::Result<i32> {
    let handed_over = std::env::var_os(UPDATED).is_some();
    // The program that handed over holds the lock for the one it handed over to.
    let _lock = (!handed_over).then(lock_for_update).transpose()?;
    if !handed_over {
        if let Some(dir) = installed_in() {
            let step = ui::step("Looking for a newer OpenHerd");
            match newer(&dir, &source(&dir)) {
                Ok(Some(program)) => {
                    step.done_as("OpenHerd is updated");
                    // The new program rebuilds the box, with its own files for it.
                    let program = program.to_string_lossy().into_owned();
                    return hand_over(&[&program, "update"], &[(UPDATED, "1")]);
                }
                Ok(None) => step.done_as("OpenHerd is the newest"),
                // The box's agent apps can be updated all the same.
                Err(e) => {
                    drop(step);
                    ui::say(&format!("    {}", crate::fail::said(&e)));
                }
            }
        } else {
            ui::say(
                "This openherd didn't come from OpenHerd's installer: update it the way you got it.",
            );
        }
    }
    sandbox::need_docker()?;
    sandbox::update()?;
    newer::box_rebuilt();
    Ok(0)
}

#[cfg(all(test, windows))]
mod windows_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sums_file_gives_each_programs_sum() {
        let sums =
            "AB12  openherd-aarch64-apple-darwin\ncd34 *openherd-x86_64-pc-windows-msvc.exe\n";
        assert_eq!(
            sum_for(sums, "openherd-aarch64-apple-darwin").as_deref(),
            Some("ab12")
        );
        assert_eq!(
            sum_for(sums, "openherd-x86_64-pc-windows-msvc.exe").as_deref(),
            Some("cd34")
        );
        assert_eq!(sum_for(sums, "openherd-x86_64-apple-darwin"), None);
    }

    #[test]
    fn this_computer_has_a_build_and_the_box_runs_linux() {
        let (mine, boxed) = assets().unwrap();
        assert!(mine.starts_with("openherd-") && boxed.ends_with("-unknown-linux-musl"));
        assert_eq!(hex(&Sha256::digest(b"")).len(), 64);
    }

    #[test]
    fn a_program_is_put_in_place_whole() {
        let dir = std::env::temp_dir().join(format!("openherd-put-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("openherd"), b"old").unwrap();
        put_in_place(&dir, "openherd", b"new").unwrap();
        assert_eq!(std::fs::read(dir.join("openherd")).unwrap(), b"new");
        assert!(!dir.join("openherd.new").exists());
        std::fs::write(dir.join("openherd.1.old"), b"older").unwrap();
        clear_old(&dir);
        assert!(!dir.join("openherd.1.old").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A source that serves `sums` as its `SHA256SUMS` and `program` as each program: its address.
    fn serve(sums: String, program: &'static [u8]) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().filter_map(Result::ok) {
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let body = if request.contains("SHA256SUMS") {
                    sums.as_bytes()
                } else {
                    program
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        at
    }

    #[test]
    fn a_newer_openherd_that_doesnt_match_its_sums_isnt_put_in_place() {
        let dir = std::env::temp_dir().join(format!("openherd-sums-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["openherd", "openherd-box"] {
            std::fs::write(dir.join(name), b"old").unwrap();
        }
        let (mine, boxed) = assets().unwrap();
        let good = hex(&Sha256::digest(b"new"));
        let sums = format!("{good}  {mine}\n{good}  {boxed}\n");
        let source = serve(sums.clone(), b"tampered");
        crate::paths::with_state(|_| {
            let got = newer(&dir, &source).unwrap_err().to_string();
            assert!(got.contains("didn't match its SHA-256 sum"), "{got}");
            let seen = newer::read(&newer::seen_file());
            assert_eq!(
                seen.sums, sums,
                "what's newer is reckoned against what it found"
            );
        });
        for name in ["openherd", "openherd-box"] {
            assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"old", "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn updates_come_from_where_the_installer_fetched_openherd() {
        let dir = std::env::temp_dir().join(format!("openherd-src-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        if std::env::var_os("OPENHERD_RUN_SOURCE").is_none() {
            assert_eq!(source(&dir), SOURCE);
            std::fs::write(dir.join(SOURCE_FILE), "http://127.0.0.1:8791/\n").unwrap();
            assert_eq!(source(&dir), "http://127.0.0.1:8791");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
