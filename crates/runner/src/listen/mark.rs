//! A mark that a program here starts an agent, or takes it off its project: the box isn't stopped
//! or restarted under it meanwhile, and no other window gives it a listener.

use std::fs::File;
use std::path::PathBuf;

use super::process::{held, take};
use crate::paths::path;

/// The mark: a file this program holds locked. It's gone when dropped, and says nothing once the
/// program ended some other way (its window closed halfway, say).
#[derive(Debug)]
pub(crate) struct Mark {
    /// The mark's file.
    file: PathBuf,
    /// The mark, locked; None when another program has one on the same agent.
    held: Option<File>,
}

impl Drop for Mark {
    fn drop(&mut self) {
        // Closed before it's removed, as Windows wants it.
        if self.held.take().is_some() {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// The agent's mark.
fn mark_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.mark")])
}

/// Marks the agent as being started, or leaving.
pub(crate) fn mark(name: &str) -> Mark {
    let file = mark_file(name);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let held = take(&file).ok().flatten();
    Mark { file, held }
}

/// Whether a program here has a mark on the agent.
pub(super) fn marked(name: &str) -> bool {
    held(&mark_file(name))
}

/// Whether a program here has a mark on any agent.
pub(crate) fn any_marked() -> bool {
    let Ok(entries) = std::fs::read_dir(path(&["agents"])) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().ends_with(".mark") && held(&e.path()))
}
