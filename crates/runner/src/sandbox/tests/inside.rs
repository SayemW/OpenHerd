//! What runs in the box: the box's settings (`SEED` in `mcp_check.py`), in a made-up home, and
//! the agent's terminal (`SESSION`).

use std::path::Path;

use clap::Parser;
use serde_json::{Value, json};

use super::{KEY, PLACEHOLDER, URL};
use crate::paths::with_state;
use crate::sandbox::InBox;
use crate::sandbox::seed::seed;
use crate::sandbox::session::{Cfg, codex_id, command, key};

const FOLDER: &str = "/home/agent/openherd/x";

/// A JSON file in a made-up home, if it's there.
fn read(home: &Path, rel: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(home.join(rel)).ok()?).ok()
}

#[test]
fn copilot_trusts_the_folder_and_its_settings_are_left_alone() {
    with_state(|home| {
        seed(home, "copilot", FOLDER, URL).unwrap();
        seed(home, "copilot", FOLDER, URL).unwrap();
        assert!(read(home, ".copilot/settings.json").is_none());
        let trusted = read(home, ".copilot/config.json").unwrap()["trustedFolders"].clone();
        assert_eq!(trusted, serde_json::json!([FOLDER]), "trusted once");
    });
}

#[test]
fn antigravity_gets_the_agents_own_placeholder_in_a_file_of_its_own() {
    with_state(|home| {
        let folder = home.join("agent");
        std::fs::create_dir_all(folder.join(".openherd")).unwrap();
        std::fs::write(folder.join(".openherd/token"), format!("{PLACEHOLDER}\n")).unwrap();
        let folder = folder.to_string_lossy().into_owned();
        let rel = ".gemini/config/mcp_config.json";
        seed(home, "antigravity", &folder, URL).unwrap();
        let server = read(home, rel).unwrap()["mcpServers"]["openherd"].clone();
        assert_eq!(server["serverUrl"], URL);
        assert_eq!(
            server["headers"]["Authorization"],
            format!("Bearer {PLACEHOLDER}")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.join(rel))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "the agent's alone");
        }
        std::fs::write(home.join("agent/.openherd/token"), KEY).unwrap();
        seed(home, "antigravity", &folder, URL).unwrap();
        let servers = read(home, rel).unwrap()["mcpServers"].clone();
        assert_eq!(servers, json!({}), "a real key: no server");
    });
}

#[test]
fn codex_trusts_the_folder_and_its_apps_stay_at_their_default() {
    with_state(|home| {
        seed(home, "codex", FOLDER, URL).unwrap();
        seed(home, "codex", FOLDER, URL).unwrap();
        let text = std::fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(!text.contains("apps") && text.contains("trust_level = \"trusted\""));
        assert!(text.starts_with("web_search = \"live\"\n"));
        assert_eq!(text.matches("[projects.").count(), 1);
    });
}

#[test]
fn opencodes_server_reads_the_key_from_openherd_token_once_there_is_one() {
    with_state(|home| {
        seed(home, "opencode", FOLDER, "").unwrap();
        assert!(
            read(home, ".config/opencode/opencode.json").is_none(),
            "no key yet: left alone"
        );
        seed(home, "opencode", FOLDER, URL).unwrap();
        let server =
            read(home, ".config/opencode/opencode.json").unwrap()["mcp"]["openherd"].clone();
        assert_eq!(server["url"], URL);
        assert_eq!(
            server["headers"]["Authorization"],
            "Bearer {env:OPENHERD_TOKEN}"
        );
    });
}

#[test]
fn claude_codes_first_run_screens_are_answered_and_its_own_settings_kept() {
    with_state(|home| {
        std::fs::write(home.join(".claude.json"), r#"{"theme":"light","x":1}"#).unwrap();
        seed(home, "claude", FOLDER, URL).unwrap();
        let d = read(home, ".claude.json").unwrap();
        assert_eq!(
            (d["theme"].as_str(), d["x"].as_i64()),
            (Some("light"), Some(1))
        );
        assert_eq!(d["hasCompletedOnboarding"], true);
        assert_eq!(d["bypassPermissionsModeAccepted"], true);
        assert_eq!(d["projects"][FOLDER]["hasTrustDialogAccepted"], true);
        assert_eq!(d["projects"][FOLDER]["hasCompletedProjectOnboarding"], true);
        let settings = read(home, ".claude/settings.json").unwrap();
        assert_eq!(settings["skipDangerousModePermissionPrompt"], true);
        assert_eq!(settings["permissions"]["denyInsteadOfPrompting"], true);
    });
}

/// An agent's folder holding `token`, in `dir`, and the terminal's settings for it.
fn session(dir: &Path, agent: &str, token: &str) -> Cfg {
    let folder = dir.join("agent");
    std::fs::create_dir_all(folder.join(".openherd")).unwrap();
    std::fs::write(folder.join(".openherd/token"), format!("{token}\n")).unwrap();
    Cfg {
        agent: agent.into(),
        folder: folder.to_string_lossy().into_owned(),
        name: "n".into(),
        title: "Copilot".into(),
        session: "s1".into(),
        mcp: URL.into(),
        ..Cfg::default()
    }
}

#[test]
fn copilot_starts_with_our_server_and_the_agents_own_placeholder() {
    with_state(|dir| {
        let cfg = session(dir, "copilot", PLACEHOLDER);
        let cmd = command(&cfg, dir, None);
        let at = cmd
            .iter()
            .position(|w| w == "--additional-mcp-config")
            .unwrap();
        let file = dir.join(crate::sandbox::session::COPILOT_MCP);
        assert_eq!(
            cmd[at + 1],
            format!("@{}", file.display()),
            "never in its words"
        );
        assert!(!cmd.iter().any(|w| w.contains(PLACEHOLDER)));
        let got: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "the agent's alone");
        }
        let server = &got["mcpServers"]["openherd"];
        assert_eq!(server["url"], URL);
        assert_eq!(
            server["headers"],
            serde_json::json!({"Authorization": format!("Bearer {PLACEHOLDER}")})
        );
        assert_eq!(
            key(Path::new(&cfg.folder)),
            PLACEHOLDER,
            "OPENHERD_TOKEN is the placeholder"
        );
    });
}

#[test]
fn the_terminal_never_passes_a_real_key() {
    with_state(|dir| {
        let cfg = session(dir, "copilot", KEY);
        assert_eq!(key(Path::new(&cfg.folder)), "");
        assert!(!command(&cfg, dir, None).contains(&"--additional-mcp-config".to_string()));
    });
}

#[test]
fn claude_code_goes_on_with_its_conversation_once_it_has_one() {
    with_state(|dir| {
        let cfg = session(dir, "claude", PLACEHOLDER);
        let first = command(&cfg, dir, Some("hello"));
        assert_eq!(
            first,
            [
                "claude",
                "--dangerously-skip-permissions",
                "--session-id",
                "s1",
                "hello"
            ]
        );
        std::fs::create_dir_all(dir.join(".claude/projects/-x")).unwrap();
        std::fs::write(dir.join(".claude/projects/-x/s1.jsonl"), "").unwrap();
        assert_eq!(
            command(&cfg, dir, None),
            ["claude", "--dangerously-skip-permissions", "--resume", "s1"]
        );
    });
}

#[test]
fn codex_resumes_its_last_conversation_in_the_folder() {
    with_state(|dir| {
        let cfg = session(dir, "codex", PLACEHOLDER);
        let bypass = "--dangerously-bypass-approvals-and-sandbox";
        assert_eq!(command(&cfg, dir, None), ["codex", bypass]);
        let day = dir.join(".codex/sessions/2026/12/17");
        std::fs::create_dir_all(&day).unwrap();
        // As JSON, so a Windows path's backslashes are written right.
        let head =
            |id: &str, cwd: &str| format!("{}\nmore\n", json!({"payload": {"id": id, "cwd": cwd}}));
        std::fs::write(day.join("rollout-1.jsonl"), head("abc", &cfg.folder)).unwrap();
        std::fs::write(day.join("rollout-2.jsonl"), head("other", "/elsewhere")).unwrap();
        assert_eq!(codex_id(dir, &cfg.folder), "abc");
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["codex", "resume", bypass, "abc", "hi"]
        );
    });
}

#[test]
fn the_others_go_on_once_they_ran_in_the_folder() {
    with_state(|dir| {
        let mut cfg = session(dir, "grok", PLACEHOLDER);
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["grok", "--always-approve", "hi"]
        );
        std::fs::write(Path::new(&cfg.folder).join(".openherd/started"), "").unwrap();
        assert_eq!(command(&cfg, dir, None), ["grok", "--always-approve", "-c"]);
        cfg.agent = "antigravity".into();
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["agy", "--dangerously-skip-permissions", "-c", "-i", "hi"]
        );
        cfg.agent = "copilot".into();
        let copilot = command(&cfg, dir, Some("hi"));
        assert_eq!(copilot[copilot.len() - 3..], ["--continue", "-i", "hi"]);
        cfg.agent = "opencode".into();
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["opencode", "--auto", "--prompt", "hi"]
        );
        let stored = dir.join(".local/share/opencode/storage/session/x");
        std::fs::create_dir_all(&stored).unwrap();
        std::fs::write(stored.join("ses_1.json"), "{}").unwrap();
        assert_eq!(
            command(&cfg, dir, None),
            ["opencode", "--auto", "--continue"]
        );
    });
}

/// The box's helpers, as `openherd box …` reads them.
#[derive(Debug, Parser)]
struct Box_ {
    #[command(subcommand)]
    cmd: InBox,
}

#[test]
fn the_helpers_read_their_words_even_an_empty_address() {
    let got = Box_::try_parse_from(["box", "seed", "claude", FOLDER, ""]).unwrap();
    let InBox::Seed { agent, folder, url } = got.cmd else {
        panic!("not seed")
    };
    assert_eq!(
        (agent.as_str(), folder.as_str(), url.as_str()),
        ("claude", FOLDER, "")
    );
    let got = Box_::try_parse_from(["box", "session", r#"{"agent":"codex"}"#]).unwrap();
    assert!(matches!(got.cmd, InBox::Session { cfg } if cfg.contains("codex")));
}
