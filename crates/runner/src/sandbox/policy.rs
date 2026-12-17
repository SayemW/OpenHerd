//! The gate's rules, `state/policy.json`: every project's repository and site, and whether agents
//! may use the person's accounts' connectors. The gate reads them again on its next request.

use std::collections::BTreeSet;
use std::io::{Seek, SeekFrom, Write};

use serde_json::{Value, json};

use crate::agents::{Meta, agents};
use crate::fail::stop;
use crate::paths::{host_of, path};
use crate::ui;

/// The gate's rules as they are: an empty object when there are none yet.
pub(crate) fn policy() -> Value {
    std::fs::read_to_string(path(&["policy.json"]))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// Whether a rule is on, as Python's `bool` reads JSON.
pub(super) fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Writes the gate's rules: every project's repository and site (the agents here, and `new`), and
/// whether agents may use the person's accounts' connectors (`accounts`; as it was if None).
pub(crate) fn write_policy(new: Option<&Meta>, accounts: Option<bool>) -> anyhow::Result<Value> {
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
    let accounts = accounts.unwrap_or_else(|| truthy(policy().get("accounts")));
    // Laid out as the runner wrote it before, so the file reads the same after an upgrade.
    let list = |items: &BTreeSet<String>| {
        let quoted: Vec<String> = items
            .iter()
            .map(|s| Value::from(s.as_str()).to_string())
            .collect();
        format!("[{}]", quoted.join(", "))
    };
    let text = format!(
        r#"{{"repos": {}, "sites": {}, "accounts": {accounts}}}"#,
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
    Ok(json!({"repos": repos, "sites": sites, "accounts": accounts}))
}

/// Lets agents use the connectors on the person's model accounts (`ChatGPT`'s apps, Copilot's,
/// Google's): their mail, calendar, files and the like (`on`), or not (`off`). Off unless turned
/// on. The gate reads it on its next request: the gate is the one lock, so nothing in the box
/// changes.
pub(crate) fn accounts(state: &str) -> anyhow::Result<()> {
    if state != "on" && state != "off" {
        let now = if truthy(policy().get("accounts")) {
            "on"
        } else {
            "off"
        };
        return Err(stop!(
            "Your accounts' connectors are {now} for your agents: openherd accounts on|off"
        ));
    }
    write_policy(None, Some(state == "on"))?;
    ui::say(if state == "on" {
        "Your agents may now use your accounts' connectors (mail, calendar, files and the like). \
         Claude Code's sign-in in the box (a setup token) has none: add an MCP server in the box \
         for it (`openherd shell`)."
    } else {
        "Your accounts' connectors are off for your agents: they can't reach your mail, calendar \
         or files."
    });
    Ok(())
}
