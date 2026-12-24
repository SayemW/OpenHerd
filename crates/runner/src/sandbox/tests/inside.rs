//! What runs in the box: the box's settings, in a made-up home, and the agent's terminal.

use std::path::Path;

use clap::Parser;
use serde_json::{Value, json};

use super::{KEY, PLACEHOLDER, URL};
use crate::paths::with_state;
use crate::sandbox::InBox;
use crate::sandbox::seed::seed;
use crate::sandbox::session::{Cfg, codex_id, command, drops_line, key};
use crate::sandbox::tidy::grok_sessions;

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

/// Antigravity asks "Do you trust the contents of this project?" even with
/// `--dangerously-skip-permissions`, unless its settings list the folder.
#[test]
fn antigravity_trusts_the_folder_and_its_settings_are_kept() {
    with_state(|home| {
        let rel = ".gemini/antigravity-cli/settings.json";
        std::fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
        let had = r#"{"model":"Gemini","trustedWorkspaces":["/home/agent/openherd/y"]}"#;
        std::fs::write(home.join(rel), had).unwrap();
        seed(home, "antigravity", FOLDER, URL).unwrap();
        seed(home, "antigravity", FOLDER, URL).unwrap();
        let d = read(home, rel).unwrap();
        assert_eq!(d["model"], "Gemini");
        assert_eq!(
            d["trustedWorkspaces"],
            json!(["/home/agent/openherd/y", FOLDER]),
            "trusted once, beside the others"
        );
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
        let got: Value = serde_json::from_str(&cmd[at + 1]).unwrap();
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

/// Copilot's own GitHub MCP server works on the person's account through Copilot's service,
/// which the gate refuses: Copilot starts without it, so it shows no failure.
/// `--continue` takes the last conversation of any agent whose folder holds the same repository.
#[test]
fn copilot_always_starts_in_its_own_conversation() {
    with_state(|dir| {
        let cfg = session(dir, "copilot", PLACEHOLDER);
        for _ in 0..2 {
            let cmd = command(&cfg, dir, Some("hi"));
            assert_eq!(cmd[cmd.len() - 3..], ["--session-id=s1", "-i", "hi"]);
            std::fs::write(Path::new(&cfg.folder).join(".openherd/started"), "").unwrap();
        }
    });
}

#[test]
fn copilot_starts_without_its_own_mcp_servers() {
    with_state(|dir| {
        let mut cfg = session(dir, "copilot", PLACEHOLDER);
        let first = command(&cfg, dir, Some("hi"));
        std::fs::write(Path::new(&cfg.folder).join(".openherd/started"), "").unwrap();
        cfg.mcp.clear();
        let again = command(&cfg, dir, None);
        for cmd in [first, again] {
            assert!(
                cmd.contains(&"--disable-builtin-mcps".to_string()),
                "{cmd:?}"
            );
        }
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
        let quiet = "notice.hide_rate_limit_model_nudge=true";
        assert_eq!(
            command(&cfg, dir, None),
            ["codex", bypass, "--no-daemon", "-c", quiet]
        );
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
            [
                "codex",
                "resume",
                bypass,
                "--no-daemon",
                "-c",
                quiet,
                "abc",
                "hi"
            ]
        );
    });
}

/// Every Codex runs its tools in its own terminal, with its own key: Codex's shared background
/// server would run them all with the key of the Codex that started it.
#[test]
fn every_codex_runs_without_the_shared_server() {
    with_state(|dir| {
        let cfg = session(dir, "codex", PLACEHOLDER);
        let fresh = command(&cfg, dir, None);
        let day = dir.join(".codex/sessions/2026/12/18");
        std::fs::create_dir_all(&day).unwrap();
        let head = json!({"payload": {"id": "abc", "cwd": cfg.folder}});
        std::fs::write(day.join("rollout-1.jsonl"), format!("{head}\n")).unwrap();
        let resumed = command(&cfg, dir, Some("hi"));
        for cmd in [fresh, resumed] {
            assert!(cmd.contains(&"--no-daemon".to_string()), "{cmd:?}");
        }
    });
}

#[test]
fn antigravity_goes_on_once_it_ran_in_the_folder() {
    with_state(|dir| {
        let cfg = session(dir, "antigravity", PLACEHOLDER);
        assert_eq!(
            command(&cfg, dir, None),
            ["agy", "--dangerously-skip-permissions"]
        );
        std::fs::write(Path::new(&cfg.folder).join(".openherd/started"), "").unwrap();
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["agy", "--dangerously-skip-permissions", "-c", "-i", "hi"]
        );
    });
}

/// Grok Build keeps a conversation from its start, and refuses to go on with one that nothing was
/// said in.
#[test]
fn grok_goes_on_once_something_was_said() {
    with_state(|dir| {
        let cfg = session(dir, "grok", PLACEHOLDER);
        let fresh = ["grok", "--always-approve"];
        assert_eq!(command(&cfg, dir, None), fresh);
        let sessions = dir.join(".grok/sessions").join(grok_sessions(&cfg.folder));
        std::fs::create_dir_all(sessions.join("one")).unwrap();
        let summary = sessions.join("one/summary.json");
        std::fs::write(&summary, r#"{"num_messages":0}"#).unwrap();
        assert_eq!(command(&cfg, dir, None), fresh);
        std::fs::write(&summary, r#"{"num_messages":3}"#).unwrap();
        assert_eq!(command(&cfg, dir, None), ["grok", "--always-approve", "-c"]);
    });
}

/// The model the person chose, and how hard it thinks, go with every start, in the words each app
/// takes them in: what one agent runs with changes nothing for the others.
#[test]
fn each_app_starts_with_the_model_the_person_chose() {
    with_state(|dir| {
        for (agent, words) in [
            ("claude", "--model m1 --effort high --session-id s1 hi"),
            ("codex", "--model m1 -c model_reasoning_effort=\"high\" hi"),
            ("antigravity", "--model m1 --effort high -i hi"),
            ("grok", "--model m1 --reasoning-effort high hi"),
            (
                "copilot",
                "--model m1 --reasoning-effort high --session-id=s1 -i hi",
            ),
        ] {
            let mut cfg = session(dir, agent, PLACEHOLDER);
            cfg.model.model = Some("m1".into());
            cfg.model.effort = Some("high".into());
            let cmd = command(&cfg, dir, Some("hi")).join(" ");
            assert!(cmd.ends_with(words), "{cmd}");
        }
        let mut cfg = session(dir, "opencode", PLACEHOLDER);
        cfg.model.model = Some("opencode/big-pickle".into());
        assert_eq!(
            command(&cfg, dir, None),
            ["opencode", "--auto", "--model", "opencode/big-pickle"]
        );
    });
}

/// `OpenCode` keeps its conversations in one database for the box (`opencode.db`), and
/// `--continue` goes on with the last one in this folder: it goes on once it ran here, whatever
/// the database holds.
#[test]
fn opencode_goes_on_once_it_ran_in_the_folder() {
    with_state(|dir| {
        let cfg = session(dir, "opencode", PLACEHOLDER);
        let data = dir.join(".local/share/opencode");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("opencode.db"), "another agent's").unwrap();
        assert_eq!(command(&cfg, dir, None), ["opencode", "--auto"]);
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["opencode", "--auto", "--prompt", "hi"]
        );
        assert!(!drops_line(&cfg));
        std::fs::write(Path::new(&cfg.folder).join(".openherd/started"), "").unwrap();
        assert_eq!(
            command(&cfg, dir, None),
            ["opencode", "--auto", "--continue"]
        );
        // It ignores `--prompt` there, so its terminal types the line.
        assert_eq!(
            command(&cfg, dir, Some("hi")),
            ["opencode", "--auto", "--continue"]
        );
        assert!(drops_line(&cfg));
    });
}

/// The folder is marked while the CLI still runs, so a terminal stopped under it (a reopen, a
/// restart of the box) still goes on with its conversation; one that quits at once isn't.
#[cfg(unix)]
#[test]
fn the_folder_is_marked_once_the_cli_has_run_a_while() {
    use crate::sandbox::session::run_cli;
    use std::time::Duration;
    with_state(|dir| {
        let (marker, seen) = (dir.join("started"), dir.join("seen"));
        let mut cli = std::process::Command::new("sh");
        cli.args(["-c", r#"sleep 1; test -e "$1" && touch "$2""#, "sh"])
            .arg(&marker)
            .arg(&seen);
        run_cli(&mut cli, &marker, Duration::from_millis(100)).unwrap();
        assert!(seen.exists(), "marked before it quit");
        let quick = dir.join("quick");
        let mut cli = std::process::Command::new("true");
        run_cli(&mut cli, &quick, Duration::from_secs(10)).unwrap();
        assert!(!quick.exists(), "it quit at once");
        let mut none = std::process::Command::new("/no/such/cli");
        assert!(run_cli(&mut none, &quick, Duration::from_secs(1)).is_err());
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
