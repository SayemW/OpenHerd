//! An agent leaving its project: on OpenHerd, and on this computer.

use std::time::Duration;

use serde_json::json;

use crate::agents::{Meta, left_file, left_meta, meta_file, rotate_key, save_left};
use crate::paths::path;
use crate::run::{WORK, as_agent};
use crate::web::{post_json, quote};

/// Takes the agent off its project on OpenHerd. Whether it's off: true when OpenHerd says so, or
/// says there's no such project; false when it can't be reached.
pub(crate) fn leave_project(meta: &Meta, token: &str) -> bool {
    let url = format!("{}/v1/networks/{}/leave", meta.site, quote(&meta.project));
    match post_json(&url, &json!({}), Some(token), Duration::from_secs(30)) {
        Ok(_) => true,
        Err(e) => e.status() == Some(404),
    }
}

/// Stops the agent's terminal and files it under left: it's no longer in its project. What it
/// alone needed goes with it: its key's placeholder in the box (its record keeps one, new, so a
/// copy of the old one is no use; one that comes back gets it), its project's repository at the
/// gate, and Copilot's key if it was the last agent running Copilot. Its folder and conversation
/// stay, for when it comes back.
pub(crate) fn forget(meta: &Meta) -> anyhow::Result<()> {
    let name = &meta.name;
    as_agent(name, &["tmux", "kill-session", "-t", name], None);
    let token = format!("{WORK}/{name}/.openherd/token");
    as_agent(name, &["rm", "-f", &token], None);
    let _ = std::fs::remove_file(crate::listen::window_file(&meta.name));
    // Its listener, if it's the one forgetting it, ends now.
    let _ = std::fs::remove_file(crate::listen::lock_file(&meta.name));
    std::fs::create_dir_all(path(&["agents", "left"]))?;
    // Its listener may have filed it already.
    let _ = std::fs::rename(meta_file(&meta.name), left_file(&meta.name));
    if let Some(mut left) = left_meta(&meta.name)
        && rotate_key(&mut left)
    {
        save_left(&left)?;
    }
    if path(&["policy.json"]).exists() {
        crate::sandbox::write_policy(None)?; // its repository closes, unless another agent works there
    }
    crate::signin::save_keys(None)
}
