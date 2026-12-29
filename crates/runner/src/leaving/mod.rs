//! An agent leaving its project: on OpenHerd, and on this computer. What it alone had goes with
//! it: its OpenHerd key from the gate at once, and a while later its folder and conversations in
//! the box (`tidy`).

mod tidy;

#[cfg(test)]
mod tests;

pub(crate) use tidy::tidy;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde_json::json;

use crate::agents::{Meta, agents, left_file, left_meta, meta_file};
use crate::paths::path;
use crate::run::in_box;
use crate::web::{post_json, quote};

/// Takes the agent off its project on OpenHerd. Whether it's off: true when OpenHerd says so, or
/// says there's no such project; false when it can't be reached.
pub(crate) fn leave_project(meta: &Meta, token: &str) -> bool {
    let url = format!("{}/v1/projects/{}/leave", meta.site, quote(&meta.project));
    match post_json(&url, &json!({}), Some(token), Duration::from_secs(30)) {
        Ok(_) => true,
        Err(e) => e.status() == Some(404),
    }
}

/// Stops the agent's terminal and files it under left: it's no longer in its project. What it
/// alone needed goes with it: its OpenHerd key from the gate (kept here, out of the gate's reach,
/// for when it comes back), its project's repository at the gate, and Copilot's key if it was
/// the last agent running Copilot.
pub(crate) fn forget(meta: &Meta) -> anyhow::Result<()> {
    in_box(&["tmux", "kill-session", "-t", &meta.name], None);
    let _ = std::fs::remove_file(crate::listen::leave_file(&meta.name));
    let _ = std::fs::remove_file(crate::listen::reopen_file(&meta.name));
    let _ = std::fs::remove_file(crate::listen::usage_file(&meta.name));
    let _ = std::fs::remove_file(crate::listen::told_file(&meta.name));
    // Its listener, if it's the one forgetting it, ends now.
    let _ = std::fs::remove_file(crate::listen::lock_file(&meta.name));
    std::fs::create_dir_all(path(&["agents", "left"]))?;
    // Its listener may have filed it already.
    let _ = std::fs::rename(meta_file(&meta.name), left_file(&meta.name));
    // Its record's time is when it left: its things in the box stay `KEEP` from then.
    let _ = std::fs::File::options()
        .write(true)
        .open(left_file(&meta.name))
        .and_then(|f| f.set_modified(SystemTime::now()));
    withdraw_key(&left_meta(&meta.name).unwrap_or_else(|| meta.clone()))?;
    // Its repository closes, unless another agent works there.
    crate::sandbox::tell_gate(None).map(drop)
}

/// Where an agent that left keeps its OpenHerd key: beside its record, where the gate can't read
/// it.
fn kept_key(name: &str) -> PathBuf {
    path(&["agents", "left", &format!("{name}.key")])
}

/// The agent's placeholder (`herd_gate_…`), as its record keeps it, if it has one.
fn placeholder(meta: &Meta) -> Option<&str> {
    let key = meta.key.as_deref()?;
    let hex = key.strip_prefix("herd_gate_")?;
    hex.bytes()
        .all(|b| b.is_ascii_alphanumeric())
        .then_some(key)
}

/// Takes the agent's OpenHerd key from the gate, which then refuses its placeholder, and keeps it
/// beside its record. An agent in its project with the same placeholder keeps it at the gate.
pub(crate) fn withdraw_key(meta: &Meta) -> std::io::Result<()> {
    let Some(placeholder) = placeholder(meta) else {
        return Ok(());
    };
    let at_gate = path(&["keys", placeholder]);
    let shared = agents()
        .iter()
        .any(|m| m.name != meta.name && m.key.as_deref() == Some(placeholder));
    if shared || !at_gate.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(path(&["agents", "left"]))?;
    std::fs::rename(at_gate, kept_key(&meta.name))
}

/// Takes the agents that left here off their projects once more, for good measure: one that
/// left while OpenHerd couldn't be reached is still listed there, and one that's off
/// already stays as it is. Those OpenHerd couldn't be reached for now either.
pub(crate) fn leave_again() -> Vec<Meta> {
    tidy::left_agents()
        .into_iter()
        .map(|(meta, _)| meta)
        .filter(|meta| {
            std::fs::read_to_string(kept_key(&meta.name))
                .is_ok_and(|key| !leave_project(meta, key.trim()))
        })
        .collect()
}

/// Puts the agent's OpenHerd key back at the gate, as it joins its project again.
pub(crate) fn restore_key(meta: &Meta) -> std::io::Result<()> {
    let kept = kept_key(&meta.name);
    let Some(placeholder) = placeholder(meta).filter(|_| kept.exists()) else {
        return Ok(());
    };
    crate::signin::private_dirs().map_err(std::io::Error::other)?;
    std::fs::rename(kept, path(&["keys", placeholder]))
}
