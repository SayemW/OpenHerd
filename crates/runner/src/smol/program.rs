//! smolvm's program on this Mac: where it is, fetching it, and how it's run. It's smolvm's own
//! release, one version, checked against its SHA-256, in OpenHerd's folder. Each machine has a
//! folder of its own for all that smolvm keeps of it, apart from any other smolvm the person has.

use std::path::{Path, PathBuf};

use crate::fail::stop;
use crate::paths::{base, path};
use crate::run::{last_chars, sh};
use crate::ui;

use super::machine::{asking, lock_file};

/// The version, its file's SHA-256, and where it is.
const VERSION: &str = "1.47.6";
const SUM: &str = "24fc246573fcd059afdc6732e8b4944f8e894a7327a7dab3916a74a5088c8f0c";
const RELEASES: &str = "https://github.com/smol-machines/smolvm/releases/download";

/// The program itself, in its [`folder`].
pub(super) const BINARY: &str = "smolvm-bin";
/// The machine that builds the box's image.
pub(super) const BUILDER: &str = "openherd-build";

/// Where this version's files are.
pub(super) fn newest() -> PathBuf {
    base().join("smolvm").join(VERSION)
}

/// The smolvm that's here: this version, or until that's fetched (an update brings another), the
/// one before it.
pub(super) fn folder() -> PathBuf {
    let newest = newest();
    if newest.is_dir() {
        return newest;
    }
    let all = std::fs::read_dir(base().join("smolvm"));
    let mut all = all.into_iter().flatten().flatten().map(|e| e.path());
    all.find(|dir| dir.join(BINARY).is_file()).unwrap_or(newest)
}

/// Whether smolvm is here.
pub(super) fn installed() -> bool {
    folder().join(BINARY).is_file()
}

/// Where smolvm keeps what it knows of the machine `name`, and the machine's own disk.
pub(super) fn data(name: &str) -> PathBuf {
    path(&["smolvm", "machines", name])
}

/// Takes away the versions before this one, which no machine runs on any more, once this one is
/// here.
pub(crate) fn tidy() {
    if !newest().join(BINARY).is_file() {
        return;
    }
    for other in std::fs::read_dir(base().join("smolvm"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if other.path() != newest() {
            let _ = std::fs::remove_dir_all(other.path());
        }
    }
}

/// The command that has smolvm do `args` to the machine `name`, with no environment but what it's
/// given here, and only in a lock: to make or start it, the machine's own, and for all else, one
/// that opens no more than the machine's folder.
pub(super) fn command(name: &str, args: &[&str]) -> Vec<String> {
    let (folder, data) = (folder(), data(name));
    let set = |name: &str, place: &Path| format!("{name}={}", place.display());
    let mut all = vec![
        "/usr/bin/env".to_string(),
        "-i".into(),
        "PATH=/usr/bin:/bin".into(),
        set("HOME", &data),
        set("TMPDIR", &data.join("tmp")),
        set("SMOLVM_DATA_DIR", &data),
        set("SMOLVM_AGENT_ROOTFS", &folder.join("agent-rootfs")),
        set("SMOLVM_LIB_DIR", &folder.join("lib")),
        // It keeps no journal of how it's used.
        "SMOLVM_USAGE=0".into(),
        // And says only what went wrong: an exec's warnings would be among its command's words.
        "RUST_LOG=smolvm=error".into(),
        "/usr/bin/sandbox-exec".into(),
    ];
    all.extend(match args.first() {
        Some(&("create" | "start")) => ["-f".into(), lock_file(name).display().to_string()],
        _ => ["-p".into(), asking(name, args)],
    });
    all.extend([folder.join(BINARY).display().to_string(), "machine".into()]);
    if let Some((what, rest)) = args.split_first() {
        all.extend([(*what).to_string(), "--name".into(), name.into()]);
        all.extend(rest.iter().map(ToString::to_string));
    }
    all
}

/// The command that runs `args`, a `docker exec …` without those two words, in that machine.
pub(super) fn exec(args: &[&str]) -> Vec<String> {
    let mut flags: Vec<&str> = Vec::new();
    let mut args = args.iter().copied();
    let mut asks = false; // it reads what this program is given
    let name = loop {
        match args.next() {
            Some("-it") => {
                asks = true;
                flags.extend(["-i", "-t"]);
            }
            Some("-i") => {
                asks = true;
                flags.push("-i");
            }
            Some(flag @ ("-u" | "-w" | "-e")) => {
                flags.push(flag);
                flags.extend(args.next());
            }
            Some(name) => break name,
            None => break "",
        }
    };
    // What it writes comes as it writes it, and whole: smolvm otherwise keeps it until the end,
    // and cuts it at 11.5 MB.
    if !asks {
        flags.push("--stream");
    }
    let mut all = vec!["exec"];
    all.extend(flags);
    all.push("--");
    all.extend(args);
    command(name, &all)
}

/// Fetches this version of smolvm, unless it's here: checked against its sum, and unpacked beside
/// its place first, so what's there is always whole.
pub(crate) fn fetch() -> anyhow::Result<()> {
    if newest().join(BINARY).is_file() {
        return Ok(());
    }
    let step = ui::step("Downloading smolvm (47 MB)");
    let base = base().join("smolvm");
    let new = base.join("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new)?;
    let file = new.join("smolvm.tar.gz");
    let name = format!("smolvm-{VERSION}-darwin-arm64");
    let url = format!("{RELEASES}/v{VERSION}/{name}.tar.gz");
    let (file_, new_) = (file.to_string_lossy(), new.to_string_lossy());
    let got = sh(&["curl", "-fsSL", &url, "-o", &file_]);
    if !got.ok() {
        return Err(stop!(
            "Couldn't download smolvm. Check your internet, then run this again.\n{}",
            last_chars(&got.stderr, 300)
        ));
    }
    if crate::update::sum_of(&file) != SUM {
        return Err(stop!(
            "smolvm's file doesn't match its checksum: the download broke. Run this again."
        ));
    }
    let unpacked = sh(&["tar", "xzf", &file_, "-C", &new_]);
    if !unpacked.ok() || !new.join(&name).join(BINARY).is_file() {
        return Err(stop!("Couldn't unpack smolvm. Run this again."));
    }
    let _ = std::fs::remove_dir_all(newest());
    std::fs::rename(new.join(&name), newest())?;
    let _ = std::fs::remove_dir_all(&new);
    step.done_as(&format!("smolvm {VERSION} is here"));
    Ok(())
}
