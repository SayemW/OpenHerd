//! `openherd box tidy`, in the box: what agents that left their project a while ago had there
//! goes. Their folders, and their conversations, which each CLI keeps in the agent's home by the
//! folder it ran in: Claude Code, Codex, Grok Build, Copilot, and Antigravity's chats.
//! Antigravity's own conversations and `OpenCode`'s are kept in databases by id, not by folder,
//! and stay.

use std::collections::HashSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::session::files_under;

/// An agent that left a while ago, as the runner tells the box: its folder, and its
/// conversation's id (Claude Code's).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Gone {
    /// Its folder, in the box.
    pub(crate) folder: String,
    /// Its conversation's id.
    #[serde(default)]
    pub(crate) session: String,
}

/// Removes, for each agent in `list` (JSON, a list of [`Gone`]), its folder under `work` and its
/// conversations under `home`. A folder that isn't one name under `work` is left alone.
pub(super) fn tidy(home: &Path, work: &Path, list: &str) -> anyhow::Result<()> {
    let gone: Vec<Gone> = serde_json::from_str(list)?;
    let gone: Vec<&Gone> = gone
        .iter()
        .filter(|g| own_folder(work, &g.folder))
        .collect();
    for g in &gone {
        let _ = std::fs::remove_dir_all(&g.folder);
        claude(home, g);
        grok(home, &g.folder);
        gemini(home, &g.folder);
    }
    let folders: HashSet<&str> = gone.iter().map(|g| g.folder.as_str()).collect();
    codex(home, &folders);
    copilot(home, &folders);
    Ok(())
}

/// Whether `name` is a plain name: no path, nothing hidden.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Whether `folder` is an agent's own: one plain name under `work`.
fn own_folder(work: &Path, folder: &str) -> bool {
    let folder = Path::new(folder);
    folder.parent() == Some(work)
        && folder
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(plain)
}

/// Removes `dir` under `home`, if it's there.
fn remove(home: &Path, dir: &[&str]) {
    let at = dir.iter().fold(home.to_path_buf(), |p, part| p.join(part));
    let _ = std::fs::remove_dir_all(at);
}

/// Claude Code's name for a folder's project: the folder, each character but letters and digits
/// a `-`.
pub(super) fn claude_project(folder: &str) -> String {
    folder
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Claude Code's: its project for the folder, and what it keeps by the conversation's id.
fn claude(home: &Path, g: &Gone) {
    remove(home, &[".claude", "projects", &claude_project(&g.folder)]);
    let id = &g.session;
    if id.len() != 36 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return;
    }
    for dir in ["file-history", "session-env", "todos", "debug"] {
        let dir = home.join(".claude").join(dir);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            if entry.file_name().to_string_lossy().starts_with(id.as_str()) {
                let path = entry.path();
                let _ = std::fs::remove_dir_all(&path).or_else(|_| std::fs::remove_file(&path));
            }
        }
    }
}

/// What Grok Build's sessions' folder names leave as they are.
const GROK_KEEPS: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Grok Build's name for a folder's sessions: the folder's path, percent-encoded.
pub(super) fn grok_sessions(folder: &str) -> String {
    utf8_percent_encode(folder, GROK_KEEPS).to_string()
}

/// Grok Build's: its sessions for the folder.
fn grok(home: &Path, folder: &str) {
    remove(home, &[".grok", "sessions", &grok_sessions(folder)]);
}

/// Antigravity's chats (Gemini's layout): under the short name `projects.json` gives the folder.
fn gemini(home: &Path, folder: &str) {
    let projects = std::fs::read(home.join(".gemini").join("projects.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    let Some(short) = projects
        .as_ref()
        .and_then(|p| p["projects"][folder].as_str())
        .filter(|s| plain(s))
    else {
        return;
    };
    remove(home, &[".gemini", "tmp", short]);
    remove(home, &[".gemini", "history", short]);
}

/// The first line of `file`, if it can be read.
fn first_line(file: &Path) -> Option<String> {
    let mut line = String::new();
    std::io::BufReader::new(std::fs::File::open(file).ok()?)
        .read_line(&mut line)
        .ok()?;
    Some(line)
}

/// Codex's: each conversation whose first line says it ran in one of `folders`.
fn codex(home: &Path, folders: &HashSet<&str>) {
    let rollout = |n: &str| {
        n.starts_with("rollout-")
            && Path::new(n)
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jsonl"))
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in ["sessions", "archived_sessions"] {
        files_under(&home.join(".codex").join(dir), &rollout, &mut found);
    }
    for file in found {
        let head: Value = first_line(&file)
            .and_then(|l| serde_json::from_str(&l).ok())
            .unwrap_or_default();
        if head["payload"]["cwd"]
            .as_str()
            .is_some_and(|cwd| folders.contains(cwd))
        {
            let _ = std::fs::remove_file(&file);
        }
    }
}

/// Copilot's: each session whose `workspace.yaml` says it ran in one of `folders`.
fn copilot(home: &Path, folders: &HashSet<&str>) {
    let Ok(entries) = std::fs::read_dir(home.join(".copilot").join("session-state")) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let text = std::fs::read_to_string(entry.path().join("workspace.yaml")).unwrap_or_default();
        let ran_in = text
            .lines()
            .find_map(|l| l.strip_prefix("cwd:"))
            .map(|cwd| {
                cwd.trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .to_string()
            });
        if ran_in.is_some_and(|cwd| folders.contains(cwd.as_str())) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
