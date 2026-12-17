//! `openherd update`: the newest OpenHerd from the site (the files the installer fetches, checked
//! against their SHA-256 sums), then the box rebuilt with the newest agent apps.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::agents::agents;
use crate::fail::stop;
use crate::paths::base;
use crate::run::hand_over;
use crate::{sandbox, ui};

/// The site's address when no agent here names one.
const SITE: &str = "https://openherd.ai";
/// Set for the new program this one hands over to, so it doesn't look for a newer one again.
const UPDATED: &str = "OPENHERD_UPDATED";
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
fn sum_of(file: &Path) -> String {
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
    if cfg!(windows) && to.exists() {
        // Windows won't replace a program that's running, but lets it be renamed.
        let old = dir.join(format!("{name}.old"));
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&to, &old)?;
    }
    std::fs::rename(&new, &to)?;
    Ok(())
}

/// Fetches `asset` from the site and checks it against `sums`.
fn fetch(site: &str, asset: &str, sums: &str) -> anyhow::Result<Vec<u8>> {
    let want =
        sum_for(sums, asset).ok_or_else(|| stop!("The site has no {asset}. Try again later."))?;
    let url = format!("{site}/run/bin/{asset}");
    let bytes = crate::web::get_bytes(&url, MOST, Duration::from_secs(300))
        .map_err(|e| stop!("Couldn't fetch {url}: {e}. Try again later."))?;
    if hex(&Sha256::digest(&bytes)) != want {
        return Err(stop!(
            "{asset} didn't match its SHA-256 sum: it wasn't put in place. Try again later."
        ));
    }
    Ok(bytes)
}

/// The newest OpenHerd, put in place of this one: the new program's path, or None when this one
/// is the newest.
fn newer(dir: &Path, site: &str) -> anyhow::Result<Option<PathBuf>> {
    let (mine, boxed) =
        assets().ok_or_else(|| stop!("OpenHerd has no build for this computer."))?;
    let sums = crate::web::get_text(
        &format!("{site}/run/bin/SHA256SUMS"),
        "text/plain",
        Duration::from_secs(60),
    )
    .map_err(|e| stop!("Couldn't reach {site} to look for a newer OpenHerd: {e}"))?
    .1;
    let program = dir.join(if cfg!(windows) {
        "openherd.exe"
    } else {
        "openherd"
    });
    let box_program = dir.join("openherd-box");
    let new_here = sum_for(&sums, &mine) != Some(sum_of(&program));
    let new_box = sum_for(&sums, &boxed) != Some(sum_of(&box_program));
    if !new_here && !new_box {
        return Ok(None);
    }
    if new_box {
        put_in_place(dir, "openherd-box", &fetch(site, &boxed, &sums)?)?;
    }
    if new_here {
        let name = program
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("openherd");
        put_in_place(dir, name, &fetch(site, &mine, &sums)?)?;
    }
    Ok(Some(program))
}

/// `openherd update`.
pub(crate) fn update() -> anyhow::Result<i32> {
    if std::env::var_os(UPDATED).is_none() {
        if let Some(dir) = installed_in() {
            let site = agents()
                .first()
                .map_or_else(|| SITE.to_string(), |m| m.site.clone());
            let step = ui::step("Looking for a newer OpenHerd");
            match newer(&dir, &site) {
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
    sandbox::update()?;
    Ok(0)
}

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
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
