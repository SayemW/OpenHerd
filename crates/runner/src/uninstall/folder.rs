//! OpenHerd's own folder (`OPENHERD_HOME`, or `~/.openherd`). It can be set to any folder, so
//! nothing is removed unless it's clearly OpenHerd's, and then only OpenHerd's own parts of it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::{Report, again, and, base, home, shown};
use crate::fail::stop;

/// What OpenHerd keeps in its folder: its state, the Docker its installer set up (on a Mac, and in
/// WSL), smolvm, and the programs.
const PARTS: [&str; 5] = ["state", "docker", "wsl", "smolvm", "runner"];
/// OpenHerd's program, as the installer names it.
const PROGRAM: &str = if cfg!(windows) {
    "openherd.exe"
} else {
    "openherd"
};

/// OpenHerd's folder, checked.
#[derive(Debug)]
pub(super) struct Folder {
    /// Where it is, with every link on the way followed.
    real: PathBuf,
    /// What's in it that isn't OpenHerd's.
    others: Vec<String>,
}

/// Finds OpenHerd's folder: None when there's none (any more). Stops if it may not be OpenHerd's.
pub(super) fn find() -> anyhow::Result<Option<Folder>> {
    find_at(&home(), &base())
}

/// The same, for the person's home folder and OpenHerd's as they're set.
pub(super) fn find_at(home: &Path, base: &Path) -> anyhow::Result<Option<Folder>> {
    let refused = |why: &str| {
        stop!(
            "Nothing was removed: {} may not be OpenHerd's own folder, as {why}. Set OPENHERD_HOME \
             to the folder OpenHerd is in, then run this again.",
            base.display()
        )
    };
    let real = match base.canonicalize() {
        Ok(real) => real,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(refused(&format!("it can't be read ({e})"))),
    };
    let home = home
        .canonicalize()
        .map_err(|e| refused(&format!("your home folder can't be read ({e})")))?;
    if home.ancestors().any(|up| same(up, &real)) {
        return Err(refused("your home folder is it, or is in it"));
    }
    let names = names_in(&real).map_err(|e| refused(&format!("it can't be read ({e})")))?;
    let others: Vec<String> = names
        .into_iter()
        .filter(|name| !PARTS.contains(&name.as_str()))
        .collect();
    // Any folder but ~/.openherd has to show it's OpenHerd's.
    if real != home.join(".openherd") {
        let runner = real.join("runner");
        if !(runner.join(PROGRAM).is_file() && runner.join("source").is_file()) {
            return Err(refused("OpenHerd's installer put no openherd in it"));
        }
        if !others.is_empty() {
            return Err(refused(&format!(
                "it holds other things too: {}",
                and(&others)
            )));
        }
    }
    Ok(Some(Folder { real, others }))
}

/// Whether two folders are the same one, whatever they're called.
fn same(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        if id(a).is_some() && id(a) == id(b) {
            return true;
        }
    }
    a == b
}

/// The names in a folder, in order.
pub(super) fn names_in(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut names = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<Vec<String>>>()?;
    names.sort();
    Ok(names)
}

impl Folder {
    /// A part of it.
    pub(super) fn at(&self, part: &str) -> PathBuf {
        self.real.join(part)
    }

    /// What goes and what stays of it. Colima, where it stays, keeps its programs, and an empty
    /// `state`: its machine has that folder open.
    pub(super) fn tell(&self, keeps_colima: bool, report: &mut Report) {
        let whole = !keeps_colima && self.others.is_empty() && self.linked().is_empty();
        report.goes(format!(
            "{}{}, with the sign-ins and keys the gate kept, and the logs",
            if whole { "" } else { "OpenHerd's files in " },
            shown(&base())
        ));
        let mut stays = self.others.clone();
        stays.extend(self.linked());
        if !stays.is_empty() {
            report.stays(format!(
                "in {}: {}, which OpenHerd didn't put there",
                shown(&base()),
                and(&stays)
            ));
        }
        let state = crate::paths::state();
        if state != base().join("state") && state.exists() {
            report.stays(format!(
                "{} (OPENHERD_RUN_HOME), with the sign-ins and keys the gate kept",
                shown(&state)
            ));
        }
    }

    /// OpenHerd's parts that are links: the person put their files elsewhere, so they stay.
    fn linked(&self) -> Vec<String> {
        PARTS
            .into_iter()
            .filter(|part| self.at(part).is_symlink())
            .map(str::to_string)
            .collect()
    }

    /// Removes a part of it, unless it's a link. No link in it is followed.
    pub(super) fn remove(&self, part: &str) -> anyhow::Result<()> {
        let at = self.at(part);
        if at.is_symlink() {
            return Ok(());
        }
        gone(clear(&at), &at)
    }

    /// Removes what's in a part of it, but not the part.
    pub(super) fn empty(&self, part: &str) -> anyhow::Result<()> {
        let at = self.at(part);
        if at.is_symlink() || !at.is_dir() {
            return Ok(());
        }
        for name in names_in(&at)? {
            let inside = at.join(name);
            let done = if inside.is_dir() && !inside.is_symlink() {
                std::fs::remove_dir_all(&inside)
            } else {
                std::fs::remove_file(&inside)
            };
            gone(done, &inside)?;
        }
        Ok(())
    }

    /// Removes the programs, this one too, then the folder if nothing else is in it.
    pub(super) fn remove_programs(&self) -> anyhow::Result<()> {
        #[cfg(windows)]
        self.move_this_program()?;
        self.remove("runner")?;
        // Another program's things keep it.
        let _ = std::fs::remove_dir(&self.real);
        Ok(())
    }

    /// Windows doesn't remove a program that runs: it's moved out of the folder, and removed
    /// once it has ended.
    #[cfg(windows)]
    fn move_this_program(&self) -> anyhow::Result<()> {
        let me = std::env::current_exe()?.canonicalize()?;
        if me.starts_with(self.at("runner")) {
            self_replace::self_delete_outside_path(&self.real)?;
        }
        Ok(())
    }
}

/// Removes a folder with all that's in it. Windows can keep what a program had open (WSL, a
/// listener) for a moment after it ended, so there it tries for a few seconds.
fn clear(dir: &Path) -> std::io::Result<()> {
    let mut done = std::fs::remove_dir_all(dir);
    let mut tries = if cfg!(windows) { 20 } else { 0 };
    while tries > 0
        && done
            .as_ref()
            .is_err_and(|e| e.kind() != ErrorKind::NotFound)
    {
        std::thread::sleep(std::time::Duration::from_millis(250));
        done = std::fs::remove_dir_all(dir);
        tries -= 1;
    }
    done
}

/// What came of removing `at`: one that's gone already is as good.
pub(super) fn gone(done: std::io::Result<()>, at: &Path) -> anyhow::Result<()> {
    match done {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(stop!("Couldn't remove {}: {e}. {}", at.display(), again()))
        }
        _ => Ok(()),
    }
}
