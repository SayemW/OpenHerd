//! The gate's rules, `state/policy.json`: every project's repository or organization, and site; and the sign-ins it
//! adds. The gate reads them again on its next request.

use std::collections::BTreeSet;
use std::io::{Seek, SeekFrom, Write};

use serde_json::{Value, json};

use crate::agents::{Meta, agents};
use crate::paths::{host_of, path};

/// The gate's rules as they are: an empty object when there are none yet.
pub(crate) fn policy() -> Value {
    std::fs::read_to_string(path(&["policy.json"]))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// Tells the gate of the agents here, and of `new`, which isn't saved yet: its rules, and the
/// sign-ins it adds. One program at a time, so of two that start an agent each, the last to save its
/// own tells of both.
pub(crate) fn tell_gate(new: Option<&Meta>) -> anyhow::Result<Value> {
    let _one = crate::lock::wait("policy.lock", || {})?;
    let rules = write_policy(new)?;
    crate::signin::save_keys(new)?;
    Ok(rules)
}

/// Writes the gate's rules: every project's repository or organization, and site (the agents
/// here, and `new`).
pub(super) fn write_policy(new: Option<&Meta>) -> anyhow::Result<Value> {
    let mut metas = agents();
    metas.extend(new.cloned());
    let repos: BTreeSet<String> = metas
        .iter()
        .filter(|m| !m.repo.is_empty())
        .map(|m| m.repo.to_lowercase())
        .collect();
    let sites: BTreeSet<String> = metas
        .iter()
        .filter(|m| !m.site.is_empty())
        .map(|m| host_of(&m.site))
        .collect();
    let rules = json!({"repos": repos, "sites": sites});
    let text = rules.to_string();
    let file = path(&["policy.json"]);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // In place: the gate's view of the file (a mount of it) follows it.
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&file)?;
    f.set_len(0)?;
    f.seek(SeekFrom::Start(0))?;
    f.write_all(text.as_bytes())?;
    Ok(rules)
}
