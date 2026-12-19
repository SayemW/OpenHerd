//! What agents that left their project leave behind, tidied each time the runner starts the box
//! or finds it running: no daemon. Their windows' files go, their OpenHerd keys go from the gate
//! (`withdraw_key`), and once they've been gone `KEEP`, their folders and conversations in the
//! box and their listeners' logs. Their records stay, and so do their keys beside them: one may
//! come back, in a new conversation once its old one is gone.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::agents::{Meta, left_file, left_meta, meta_file};
use crate::paths::path;
use crate::run::{BOX, WORK, in_box};
use crate::sandbox::{BOX_BIN, Gone, running};

use super::withdraw_key;

/// How long an agent's folder and conversations stay in the box after it left its project.
pub(crate) const KEEP: Duration = Duration::from_hours(7 * 24);

/// The agents that left their project, each with when it left (its record's time).
pub(super) fn left_agents() -> Vec<(Meta, SystemTime)> {
    let Ok(entries) = std::fs::read_dir(path(&["agents", "left"])) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|file| {
            let meta = left_meta(file.file_stem()?.to_str()?)?;
            let when = std::fs::metadata(file).ok()?.modified().ok()?;
            Some((meta, when))
        })
        .collect()
}

/// Whether what the agent had in the box goes now: it left `KEEP` ago or more, isn't `back`
/// (joining its project again), and no agent in a project has its name (and so its folder).
fn due(meta: &Meta, when: SystemTime, back: Option<&str>) -> bool {
    let old = SystemTime::now()
        .duration_since(when)
        .is_ok_and(|age| age >= KEEP);
    old && !meta.tidied
        && !meta.name.is_empty()
        && Some(meta.name.as_str()) != back
        && !meta_file(&meta.name).exists()
}

/// Removes the windows' files of agents with no record here: they left, and their window may
/// have said it was open once more as they went.
fn stray_windows() {
    let Ok(entries) = std::fs::read_dir(path(&["agents"])) else {
        return;
    };
    for file in entries.filter_map(Result::ok).map(|e| e.path()) {
        if file.extension().is_some_and(|x| x == "window")
            && let Some(name) = file.file_stem().and_then(|n| n.to_str())
            && !meta_file(name).exists()
        {
            let _ = std::fs::remove_file(&file);
        }
    }
}

/// Tidies up after the agents that left their project, but `back`, which is joining it again.
/// Best effort: what can't be done now is done next time.
pub(crate) fn tidy(back: Option<&str>) {
    stray_windows();
    let left = left_agents();
    for (meta, _) in &left {
        if Some(meta.name.as_str()) != back {
            let _ = withdraw_key(meta);
        }
    }
    let due: Vec<&(Meta, SystemTime)> = left
        .iter()
        .filter(|(meta, when)| due(meta, *when, back))
        .collect();
    if due.is_empty() || !running(BOX) {
        return;
    }
    let gone: Vec<Gone> = due
        .iter()
        .map(|(meta, _)| Gone {
            folder: format!("{WORK}/{}", meta.name),
            session: meta.session.clone(),
        })
        .collect();
    let Ok(list) = serde_json::to_string(&gone) else {
        return;
    };
    if !in_box(&[BOX_BIN, "box", "tidy", &list], None).ok() {
        return;
    }
    for (meta, when) in due {
        tidied(meta, *when);
        let _ = std::fs::remove_file(path(&["log", &format!("{}-listen.log", meta.name)]));
    }
}

/// Notes in the agent's record that its things in the box are gone, keeping the record's time
/// (when it left).
fn tidied(meta: &Meta, when: SystemTime) {
    let meta = Meta {
        tidied: true,
        ..meta.clone()
    };
    let file = left_file(&meta.name);
    let Ok(text) = serde_json::to_string_pretty(&meta) else {
        return;
    };
    if std::fs::write(&file, text).is_ok() {
        let _ = std::fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|f| f.set_modified(when));
    }
}
