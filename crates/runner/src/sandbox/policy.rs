//! The gate's rules, `state/policy.json`: every project's repository and site. The gate reads
//! them again on its next request.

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

/// Writes the gate's rules: every project's repository and site (the agents here, and `new`).
pub(crate) fn write_policy(new: Option<&Meta>) -> anyhow::Result<Value> {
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
    // Laid out as the runner wrote it before, so the file reads the same after an upgrade.
    let list = |items: &BTreeSet<String>| {
        let quoted: Vec<String> = items
            .iter()
            .map(|s| Value::from(s.as_str()).to_string())
            .collect();
        format!("[{}]", quoted.join(", "))
    };
    let text = format!(
        r#"{{"repos": {}, "sites": {}}}"#,
        list(&repos),
        list(&sites)
    );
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
    Ok(json!({"repos": repos, "sites": sites}))
}
