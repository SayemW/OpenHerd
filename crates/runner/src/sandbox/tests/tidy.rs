//! `openherd box tidy`: an agent that left a while ago loses its folder and its conversations in
//! every CLI that keeps them by folder; other agents keep theirs. In a home of its own.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::super::tidy::{Gone, claude_project, grok_sessions, tidy};

/// A file at `rel` under `dir`, with `text`.
fn put(dir: &Path, rel: &str, text: &str) -> PathBuf {
    let file = dir.join(rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

/// Codex's first line of a conversation that ran in `cwd`.
fn codex_head(cwd: &str) -> String {
    json!({"type": "session_meta", "payload": {"id": "x", "cwd": cwd}}).to_string() + "\n{}\n"
}

/// What two agents keep in a home: `gone-agent-1`'s (which go) and `stays-2`'s (which stay).
fn conversations(home: &Path, gone: &str, stays: &str) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (claude, grok) = (claude_project, grok_sessions);
    let session = "0d714c11-68fc-4d65-b5c9-06f3d14ae6de";
    let projects = json!({"projects": {gone: "gone-agent-1", stays: "stays-2"}});
    put(home, ".gemini/projects.json", &projects.to_string());
    let go = vec![
        put(
            home,
            &format!(".claude/projects/{}/{session}.jsonl", claude(gone)),
            "{}",
        ),
        put(home, &format!(".claude/file-history/{session}/a"), "x"),
        put(
            home,
            &format!(".claude/todos/{session}-agent-{session}.json"),
            "[]",
        ),
        put(
            home,
            ".codex/sessions/2026/12/10/rollout-1-a.jsonl",
            &codex_head(gone),
        ),
        put(home, &format!(".grok/sessions/{}/s.json", grok(gone)), "{}"),
        put(
            home,
            ".copilot/session-state/a1/workspace.yaml",
            &format!("id: a1\ncwd: {gone}\n"),
        ),
        put(home, ".gemini/tmp/gone-agent-1/chats/c.json", "{}"),
    ];
    let keep = vec![
        put(
            home,
            &format!(".claude/projects/{}/other.jsonl", claude(stays)),
            "{}",
        ),
        put(
            home,
            ".claude/file-history/11111111-68fc-4d65-b5c9-06f3d14ae6de/a",
            "x",
        ),
        put(
            home,
            ".codex/sessions/2026/12/10/rollout-2-b.jsonl",
            &codex_head(stays),
        ),
        put(
            home,
            &format!(".grok/sessions/{}/s.json", grok(stays)),
            "{}",
        ),
        put(
            home,
            ".copilot/session-state/b2/workspace.yaml",
            &format!("id: b2\ncwd: {stays}\n"),
        ),
        put(home, ".gemini/tmp/stays-2/chats/c.json", "{}"),
        put(home, ".local/share/opencode/opencode.db", "db"),
    ];
    (go, keep)
}

#[test]
fn an_agent_gone_a_while_loses_its_folder_and_conversations_and_no_one_else_does() {
    let dir = std::env::temp_dir().join(format!("openherd-tidy-{}", uuid::Uuid::new_v4()));
    let (home, work) = (dir.join("home"), dir.join("home/openherd"));
    let gone = work.join("gone-agent-1").to_string_lossy().into_owned();
    let stays = work.join("stays-2").to_string_lossy().into_owned();
    let (go, keep) = conversations(&home, &gone, &stays);
    let mut go = go;
    go.push(put(&work, "gone-agent-1/src/main.rs", "fn main() {}"));
    let mut keep = keep;
    keep.push(put(&work, "stays-2/src/main.rs", "fn main() {}"));
    let outside = put(&dir, "elsewhere/keep.txt", "mine");
    let list = json!([
        {"folder": gone, "session": "0d714c11-68fc-4d65-b5c9-06f3d14ae6de"},
        // Not an agent's folder: each is left alone.
        {"folder": dir.join("elsewhere").to_string_lossy(), "session": ""},
        {"folder": work.to_string_lossy(), "session": ""},
        {"folder": format!("{}/../elsewhere", work.display()), "session": ""},
        {"folder": format!("{gone}/src"), "session": ""},
        {"folder": stays.replace("stays-2", ".hidden"), "session": ""},
    ]);
    tidy(&home, &work, &list.to_string()).unwrap();
    for f in &go {
        assert!(!f.exists(), "{} is gone", f.display());
    }
    assert!(!Path::new(&gone).exists());
    for f in keep.iter().chain([&outside]) {
        assert!(f.exists(), "{} stays", f.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_cli_names_a_folders_conversations_as_it_does_in_the_box() {
    let folder = "/home/agent/openherd/calm-kiwi-58";
    assert_eq!(claude_project(folder), "-home-agent-openherd-calm-kiwi-58");
    assert_eq!(
        grok_sessions(folder),
        "%2Fhome%2Fagent%2Fopenherd%2Fcalm-kiwi-58"
    );
}

#[test]
fn the_runner_and_the_box_read_the_same_list() {
    let gone = Gone {
        folder: "/home/agent/openherd/x".into(),
        session: "s".into(),
    };
    let text = serde_json::to_string(std::slice::from_ref(&gone)).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Gone>>(&text).unwrap(), [gone]);
    assert!(tidy(Path::new("/nowhere"), Path::new("/nowhere/w"), "not json").is_err());
}
