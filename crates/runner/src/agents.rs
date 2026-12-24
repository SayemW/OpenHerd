//! The agents on this computer: their records (`state/agents/NAME.json`, and `agents/left/` for
//! those that left their project), and the CLIs they run.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::fail::stop;
use crate::model::Model;
use crate::paths::path;

/// An agent CLI the box runs: its id (as in `--agent`), its name, and what its terminal shows
/// while it works and once its usage has run out.
#[derive(Debug)]
pub(crate) struct Cli {
    /// Its id, as `--agent` takes it.
    pub(crate) id: &'static str,
    /// Its name, for the person.
    pub(crate) name: &'static str,
    /// Its program in the box.
    pub(crate) program: &'static str,
    /// What its terminal shows while it works.
    pub(crate) busy: &'static [&'static str],
    /// What it says once its usage has run out, as patterns (any case, a space for any blank
    /// space): its own words, read from its terminal (`listen::spent`).
    pub(crate) spent: &'static [&'static str],
    /// The key that closes the menu it shows then (to upgrade, say), and picks nothing: None if
    /// it shows none, or its key hasn't been seen to work.
    pub(crate) close_menu: Option<&'static str>,
}

/// Every CLI the box runs.
pub(crate) const CLIS: [Cli; 6] = [
    Cli {
        id: "claude",
        name: "Claude Code",
        program: "claude",
        busy: &["esc to interrupt"],
        spent: &[
            r"you've (?:hit|reached) your (?:\w+ )*limit",
            r"you're out of (?:extra usage|usage credits)",
        ],
        close_menu: None,
    },
    Cli {
        id: "codex",
        name: "Codex",
        program: "codex",
        busy: &["esc to interrupt"],
        spent: &[
            r"you've hit your usage limit",
            r"you(?:'ve)? (?:hit|reached) your (?:\w+ )*(?:spend|credit) (?:limit|cap)",
            r"(?:you're|your workspace is) out of credits",
        ],
        close_menu: None,
    },
    Cli {
        id: "antigravity",
        name: "Antigravity",
        program: "agy",
        busy: &["esc to interrupt", "esc to cancel"],
        spent: &[
            r"reached your .{0,80}quota limit",
            r"quota limit reached",
            r"individual quota reached",
            r"out of ai credits",
        ],
        close_menu: None,
    },
    Cli {
        id: "grok",
        name: "Grok Build",
        program: "grok",
        busy: &["[stop]", "waiting for response"],
        spent: &[
            r"used all the included free usage",
            r"free-usage-exhausted",
            r"you(?:'ve)? hit your (?:free usage limit|weekly limit|spending cap)",
        ],
        close_menu: Some("X"),
    },
    Cli {
        id: "copilot",
        name: "Copilot",
        program: "copilot",
        busy: &["ctrl+c interrupt"],
        spent: &[
            r"you've (?:hit|reached) (?:your|the) (?:[\w-]+ )*limit",
            r"you've run out of your included ai credits",
        ],
        close_menu: None,
    },
    Cli {
        id: "opencode",
        name: "OpenCode",
        program: "opencode",
        busy: &["esc interrupt", "esc to interrupt"],
        spent: &[r"free usage exceeded", r"usage limit reached"],
        close_menu: None,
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
    /// Where the project's code is on GitHub: a repository (`owner/name`), an organization
    /// (`owner`), or empty.
    #[serde(default)]
    pub(crate) repo: String,
    /// Its conversation's id, which its CLI resumes.
    #[serde(default)]
    pub(crate) session: String,
    /// The model it runs with, and how hard it thinks, if the person chose.
    #[serde(flatten)]
    pub(crate) model: Model,
    /// When it was started, in seconds since 1970.
    #[serde(default)]
    pub(crate) started: f64,
    /// Its OpenHerd key's placeholder (`herd_gate_…`): the real key is kept with the gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
    /// Whether its folder and conversations in the box are gone: a while after it left its
    /// project (see `leaving::tidy`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) tidied: bool,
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

/// Where the record of an agent that signed up, but isn't in its project yet, is.
pub(crate) fn joining_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.joining")])
}

fn read(file: &PathBuf) -> Option<Meta> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// The agent's record, if it's here.
pub(crate) fn try_meta(name: &str) -> Option<Meta> {
    read(&meta_file(name))
}

/// The agent's record, or a stop that says there's no such agent here, and names those there are,
/// or how to bring this one back.
pub(crate) fn load_meta(name: &str) -> anyhow::Result<Meta> {
    try_meta(name).ok_or_else(|| match (left_meta(name), agents().as_slice()) {
        (Some(left), _) => gone(&left),
        (None, []) => none_yet(),
        (None, all) => stop!(
            "No agent called {name} here. Your agents here: {}",
            names(all)
        ),
    })
}

/// Says that this agent left its project, and what brings it back.
fn gone(left: &Meta) -> anyhow::Error {
    stop!(
        "{0} left {1}. To bring it back: openherd open {0}",
        left.name,
        left.project
    )
}

fn none_yet() -> anyhow::Error {
    match lately_left().first() {
        Some((_, left)) => gone(left),
        None => stop!(
            "No agent here yet. Pick one under Help build, on a project's page: \
             https://openherd.ai/projects"
        ),
    }
}

/// The agents' names, for the person to pick one.
fn names(agents: &[Meta]) -> String {
    let names: Vec<&str> = agents.iter().map(|m| m.name.as_str()).collect();
    names.join(", ")
}

/// The record of an agent that left its project, if it's here.
pub(crate) fn left_meta(name: &str) -> Option<Meta> {
    read(&left_file(name))
}

/// The agents that left their project lately (at most five) and aren't back, newest first, with
/// when each left (seconds since 1970).
pub(crate) fn lately_left() -> Vec<(f64, Meta)> {
    let Ok(entries) = std::fs::read_dir(path(&["agents", "left"])) else {
        return Vec::new();
    };
    let mut left: Vec<(f64, Meta)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| {
            let when = std::fs::metadata(&p).ok()?.modified().ok()?;
            let when = when.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some((when.as_secs_f64(), read(&p)?))
        })
        .filter(|(_, m)| !m.name.is_empty() && !meta_file(&m.name).exists())
        .collect();
    left.sort_by(|a, b| b.0.total_cmp(&a.0));
    left.truncate(5);
    left
}

/// The record of an agent that signed up, but isn't in its project yet, if it's here.
pub(crate) fn joining_meta(name: &str) -> Option<Meta> {
    read(&joining_file(name))
}

/// Saves the agent's record.
pub(crate) fn save_meta(meta: &Meta) -> anyhow::Result<()> {
    write(&meta_file(&meta.name), meta)
}

/// Saves the record of an agent that signed up, but isn't in its project yet.
pub(crate) fn save_joining(meta: &Meta) -> anyhow::Result<()> {
    write(&joining_file(&meta.name), meta)
}

fn write(file: &PathBuf, meta: &Meta) -> anyhow::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, serde_json::to_string_pretty(meta)?)?;
    Ok(())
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
        0 => Err(none_yet()),
        1 => Ok(all.remove(0)),
        _ => Err(stop!("Which agent? Add its name: {}", names(&all))),
    }
}

/// The agent's real OpenHerd key, for listening and leaving from this computer, or None until it
/// has signed up. The box holds only a placeholder; the real key is kept with the gate, under
/// `state/keys/`. The placeholder comes from the agent's record here, which the agent can't
/// change.
pub(crate) fn agent_key(meta: &Meta) -> Option<String> {
    let token = meta.key.clone()?;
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
    fn an_agent_that_left_can_be_brought_back_until_it_is() {
        crate::paths::with_state(|_| {
            assert!(load_meta("calm-kiwi-58").is_err_and(|e| !e.to_string().contains("open ")));
            let of = |name: &str| {
                let text = format!(
                    r#"{{"name":"{name}","agent":"claude","project":"p","site":"https://openherd.ai",
                    "repo":"","session":"s","started":1.5}}"#
                );
                serde_json::from_str::<Meta>(&text).unwrap()
            };
            for (name, secs) in [("calm-kiwi-58", 100), ("brave-fox-91", 200)] {
                write(&left_file(name), &of(name)).unwrap();
                let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
                let file = std::fs::File::options().write(true).open(left_file(name));
                file.unwrap().set_modified(when).unwrap();
            }
            let left = || -> Vec<String> { lately_left().into_iter().map(|l| l.1.name).collect() };
            assert_eq!(left(), ["brave-fox-91", "calm-kiwi-58"], "newest first");
            let none = pick(None).unwrap_err().to_string();
            assert!(none.ends_with("openherd open brave-fox-91"), "{none}");
            // Back in its project: not among those that left.
            save_meta(&of("brave-fox-91")).unwrap();
            assert_eq!(left(), ["calm-kiwi-58"]);
            let gone = load_meta("calm-kiwi-58").unwrap_err().to_string();
            assert!(gone.ends_with("openherd open calm-kiwi-58"), "{gone}");
        });
    }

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
    fn an_unknown_cli_is_named_plainly() {
        let meta = Meta {
            agent: "other".into(),
            ..Meta::default()
        };
        assert_eq!(cli_name(&meta), "your agent");
    }

    #[test]
    fn a_name_that_isnt_here_is_answered_with_those_that_are() {
        let said = |name: &str| pick(Some(name)).unwrap_err().to_string();
        crate::paths::with_state(|_| {
            assert!(said("NAME").starts_with("No agent here yet."));
            for name in ["wren", "finch"] {
                save_meta(&Meta {
                    name: name.into(),
                    ..Meta::default()
                })
                .unwrap();
            }
            let no = said("NAME");
            assert_eq!(
                no,
                "No agent called NAME here. Your agents here: finch, wren"
            );
            assert_eq!(pick(Some("wren")).unwrap().name, "wren");
        });
    }
}
