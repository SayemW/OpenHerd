//! What smolvm's part takes on this Mac's disk, and taking it away.

use std::path::{Path, PathBuf};

use crate::paths::{base, path};
use crate::run::sh;

use super::machine::{lock_file, remove};
use super::program;
use super::{boxes, image};

/// What it takes, in bytes: the box's image, the agents' files, and the rest, which builds and
/// runs the box. None when it can't be added up.
pub(crate) fn takes() -> Option<(u64, u64, u64)> {
    let image = bytes(&image::folder())? + bytes(&program::data(crate::run::BOX)).unwrap_or(0);
    let files = left();
    let all = bytes(&path(&["smolvm"]))? + bytes(&base().join("smolvm")).unwrap_or(0);
    Some((image, files, all.saturating_sub(image + files)))
}

/// What `place` takes, in bytes: of a file with gaps, such as a disk's, what's in it.
pub(super) fn bytes(place: &Path) -> Option<u64> {
    let said = sh(&["du", "-sk", &place.to_string_lossy()]).stdout;
    let kib: u64 = said.split_whitespace().next()?.parse().ok()?;
    Some(kib * 1024)
}

/// The machines there are, by name.
pub(super) fn machines() -> Vec<String> {
    let all = std::fs::read_dir(path(&["smolvm", "machines"]));
    let all = all.into_iter().flatten().flatten();
    all.map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Stops every machine there is and takes it away, with all it kept. The agents' disk stays.
pub(crate) fn remove_all() {
    for name in machines() {
        if remove(&name).is_ok() {
            forget(&name);
        }
    }
}

/// Takes away what can be made again, once the sandbox has moved to Docker: every machine, and the
/// box's image. The agents' disk stays, as the copy of their files from before.
pub(super) fn only_files() {
    remove_all();
    let _ = std::fs::remove_dir_all(image::folder());
}

/// What the agents' files take here, in bytes: once the sandbox has moved to Docker, as they were.
pub(crate) fn left() -> u64 {
    let disks = [boxes::disk(), boxes::old_disk()];
    let disks = disks.iter().filter(|disk| disk.exists());
    disks.filter_map(|disk| bytes(disk)).sum()
}

/// Takes away what's kept of the machine `name`, which is gone: smolvm's copies of the image, and
/// its lock.
pub(super) fn forget(name: &str) {
    let kept: PathBuf = program::data(name);
    let _ = std::fs::remove_dir_all(kept);
    let lock = lock_file(name);
    for file in [lock.with_extension("made"), lock] {
        let _ = std::fs::remove_file(file);
    }
}

/// Takes away what sign-ins that were cut off left: their machines, whose programs are gone.
pub(super) fn tidy_sign_ins() {
    for name in machines() {
        let pid = name.strip_prefix(crate::signin::SIGN_IN);
        if pid.is_some_and(|pid| !sh(&["ps", "-p", pid]).ok()) && remove(&name).is_ok() {
            forget(&name);
        }
    }
}
