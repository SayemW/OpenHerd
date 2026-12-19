//! The links OpenHerd's installer makes to its programs, outside its folder. Each is told by
//! where it points: anything else of that name is another program's.

use std::path::{Path, PathBuf};

use super::folder::gone;
use super::{base, home};

/// Docker's plugins folder, where the installer links Docker's builder: where Docker's command
/// looks for them.
pub(super) fn docker_plugins() -> PathBuf {
    #[cfg(not(test))]
    if let Some(dir) = std::env::var_os("DOCKER_CONFIG").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join("cli-plugins");
    }
    home().join(".docker").join("cli-plugins")
}

/// Whether `link` is a link to `program`, a file in OpenHerd's folder (as [`super::folder`] found
/// it, or as `OPENHERD_HOME` writes it, which is how the installer does).
pub(super) fn to(link: &Path, program: &Path) -> bool {
    let Ok(target) = std::fs::read_link(link) else {
        return false;
    };
    let written = base().canonicalize().ok().and_then(|real| {
        program
            .strip_prefix(real)
            .ok()
            .map(|rest| base().join(rest))
    });
    target == program || written.is_some_and(|written| target == written)
}

/// Removes a link, not what it points to.
pub(super) fn remove(link: &Path) -> anyhow::Result<()> {
    gone(std::fs::remove_file(link), link)
}
