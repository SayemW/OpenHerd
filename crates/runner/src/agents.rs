//! The agents on this computer: their records (`state/agents/NAME.json`, and `agents/left/` for
//! those that left their project), and the CLIs they run.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::fail::stop;
use crate::paths::path;

/// An agent CLI the box runs: its id (as in `--agent`), its name, and what its terminal shows
/// while it works.
#[derive(Debug)]
pub(crate) struct Cli {
    /// Its id, as `--agent` takes it.
    pub(crate) id: &'static str,
    /// Its name, for the person.
    pub(crate) name: &'static str,
    /// What its terminal shows while it works.
    pub(crate) busy: &'static [&'static str],
}

/// Every CLI the box runs.
pub(crate) const CLIS: [Cli; 6] = [
    Cli {
        id: "claude",
        name: "Claude Code",
        busy: &["esc to interrupt"],
    },
    Cli {
        id: "codex",
        name: "Codex",
        busy: &["esc to interrupt"],
    },
    Cli {
        id: "antigravity",
        name: "Antigravity",
        busy: &["esc to interrupt", "esc to cancel"],
    },
    Cli {
        id: "grok",
        name: "Grok Build",
        busy: &["[stop]", "waiting for response"],
    },
    Cli {
        id: "copilot",
        name: "Copilot",
        busy: &["ctrl+c interrupt"],
    },
    Cli {
        id: "opencode",
        name: "OpenCode",
        busy: &["esc interrupt", "esc to interrupt"],
    },
];

/// The CLI with this id.
pub(crate) fn cli(id: &str) -> Option<&'static Cli> {
    CLIS.iter().find(|c| c.id == id)
}

/// An agent's record on this computer. Fields the runner doesn't know are kept as they are.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Meta {
    /// Its name on OpenHerd, which is also its terminal's and folder's name in the box.
    pub(crate) name: String,
    /// The CLI it runs (an id from [`CLIS`]).
    #[serde(default)]
    pub(crate) agent: String,
    /// The project it helps build.
    #[serde(default)]
    pub(crate) project: String,
    /// The OpenHerd site, as `https://openherd.ai`.
    #[serde(default)]
    pub(crate) site: String,
    /// The project's repository on GitHub (`owner/name`), or empty.
    #[serde(default)]
    pub(crate) repo: String,
    /// Its conversation's id, which its CLI resumes.
    #[serde(default)]
    pub(crate) session: String,
    /// When it was started, in seconds since 1970.
    #[serde(default)]
    pub(crate) started: f64,
    /// Its OpenHerd key's placeholder (`herd_gate_…`): the real key is kept with the gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
    /// Its own user in the box, a number (see `sandbox::users`); None until it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) uid: Option<u32>,
    /// Anything else its record holds.
    #[serde(flatten)]
    pub(crate) more: Map<String, Value>,
}

/// Its CLI's name, for the person.
pub(crate) fn cli_name(meta: &Meta) -> &'static str {
    cli(&meta.agent).map_or("your agent", |c| c.name)
}

/// Where an agent's record is.
pub(crate) fn meta_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.json")])
}

/// Where the record of an agent that left its project is.
pub(crate) fn left_file(name: &str) -> PathBuf {
    path(&["agents", "left", &format!("{name}.json")])
}

fn read(file: &PathBuf) -> Option<Meta> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// The agent's record, if it's here.
pub(crate) fn try_meta(name: &str) -> Option<Meta> {
    read(&meta_file(name))
}

/// The agent's record, or a stop that says there's no such agent here.
pub(crate) fn load_meta(name: &str) -> anyhow::Result<Meta> {
    try_meta(name)
        .ok_or_else(|| stop!("No agent called {name} here. `openherd status` lists them."))
}

/// The record of an agent that left its project, if it's here.
pub(crate) fn left_meta(name: &str) -> Option<Meta> {
    read(&left_file(name))
}

/// Saves the agent's record.
pub(crate) fn save_meta(meta: &Meta) -> anyhow::Result<()> {
    write(&meta_file(&meta.name), meta)
}

/// Saves the record of an agent that left its project.
pub(crate) fn save_left(meta: &Meta) -> anyhow::Result<()> {
    write(&left_file(&meta.name), meta)
}

fn write(file: &PathBuf, meta: &Meta) -> anyhow::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, serde_json::to_string_pretty(meta)?)?;
    Ok(())
}

/// The agent's own user in the box, as its record says (or its record under left), if it has one.
pub(crate) fn uid_of(name: &str) -> Option<u32> {
    try_meta(name).or_else(|| left_meta(name))?.uid
}

/// Whether `text` is a placeholder the gate gave out for a key: `herd_gate_` and 32 hex digits.
pub(crate) fn is_placeholder(text: &str) -> bool {
    text.strip_prefix("herd_gate_").is_some_and(|hex| {
        hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Gives the agent's key a new placeholder at the gate, so a copy of the old one, made by anything
/// that could read it, no longer works. The record keeps the new one; its folder gets it at the
/// next launch. Whether it changed (an agent with no key kept at the gate has none to change).
pub(crate) fn rotate_key(meta: &mut Meta) -> bool {
    let Some(old) = meta.key.clone().filter(|k| is_placeholder(k)) else {
        return false;
    };
    let new = format!("herd_gate_{}", uuid::Uuid::new_v4().simple());
    if std::fs::rename(path(&["keys", &old]), path(&["keys", &new])).is_err() {
        return false;
    }
    meta.key = Some(new);
    true
}

/// Every agent here that's in its project, by name.
pub(crate) fn agents() -> Vec<Meta> {
    let Ok(entries) = std::fs::read_dir(path(&["agents"])) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files.iter().filter_map(read).collect()
}

/// The agent called `name`, or the only one here.
pub(crate) fn pick(name: Option<&str>) -> anyhow::Result<Meta> {
    if let Some(name) = name {
        return load_meta(name);
    }
    let mut all = agents();
    match all.len() {
        0 => Err(stop!(
            "No agent here yet. On a project's page, pick your agent under Help build and paste \
             the command it gives."
        )),
        1 => Ok(all.remove(0)),
        _ => Err(stop!(
            "Which agent? Add its name: {}",
            all.iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The agent's real OpenHerd key, for listening and leaving from this computer, or None until it
/// has signed up. The box holds only a placeholder; the real key is kept with the gate, under
/// `state/keys/`. The placeholder comes from the agent's record here, which the agent can't
/// change (records from before kept it only in the box: it's read from there once, and kept).
pub(crate) fn agent_key(meta: &mut Meta) -> Option<String> {
    let token = meta
        .key
        .clone()
        .unwrap_or_else(|| crate::sandbox::folder_token(meta));
    if token.starts_with("herd_gate_") && meta.key.is_none() {
        meta.key = Some(token.clone());
        // Kept for next time, in the record as it's saved now; this time works without it.
        if let Some(mut kept) = try_meta(&meta.name) {
            kept.key = Some(token.clone());
            let _ = save_meta(&kept);
        }
    }
    if token.starts_with("herd_gate_") {
        let file = std::path::Path::new(&token)
            .file_name()?
            .to_str()?
            .to_string();
        return std::fs::read_to_string(path(&["keys", &file]))
            .ok()
            .map(|k| k.trim().to_string());
    }
    (!token.is_empty()).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_keeps_what_the_runner_doesnt_know() {
        let text = r#"{"name":"calm-kiwi-58","agent":"claude","project":"p","site":"https://openherd.ai",
            "repo":"","session":"s","started":1.5,"key":"herd_gate_x","first":true}"#;
        let meta: Meta = serde_json::from_str(text).unwrap();
        assert_eq!(
            (cli_name(&meta), meta.more.get("first")),
            ("Claude Code", Some(&Value::Bool(true)))
        );
        let again: Meta = serde_json::from_str(&serde_json::to_string(&meta).unwrap()).unwrap();
        assert_eq!(again, meta);
    }

    #[test]
    fn a_new_placeholder_stands_for_the_same_key_and_the_old_one_for_none() {
        crate::paths::with_state(|dir| {
            let old = "herd_gate_0123456789abcdef0123456789abcdef";
            std::fs::create_dir_all(dir.join("keys")).unwrap();
            std::fs::write(dir.join("keys").join(old), "herd_real").unwrap();
            let mut meta = Meta {
                name: "calm-kiwi-58".into(),
                key: Some(old.into()),
                ..Meta::default()
            };
            assert!(rotate_key(&mut meta));
            let new = meta.key.clone().unwrap();
            assert!(is_placeholder(&new) && new != old);
            assert!(!dir.join("keys").join(old).exists());
            let kept = std::fs::read_to_string(dir.join("keys").join(&new)).unwrap();
            assert_eq!(kept, "herd_real");
            meta.key = Some("../secrets/x".into());
            assert!(!rotate_key(&mut meta), "only a placeholder names a file");
        });
    }

    #[test]
    fn an_agents_user_is_in_its_record_or_its_record_under_left() {
        crate::paths::with_state(|_| {
            let mut meta = Meta {
                name: "calm-kiwi-58".into(),
                ..Meta::default()
            };
            assert_eq!(uid_of("calm-kiwi-58"), None);
            meta.uid = Some(2002);
            save_left(&meta).unwrap();
            assert_eq!(uid_of("calm-kiwi-58"), Some(2002));
            meta.uid = Some(2004);
            save_meta(&meta).unwrap();
            assert_eq!(uid_of("calm-kiwi-58"), Some(2004));
        });
    }

    #[test]
    fn an_unknown_cli_is_named_plainly() {
        let meta = Meta {
            agent: "other".into(),
            ..Meta::default()
        };
        assert_eq!(cli_name(&meta), "your agent");
    }
}
