//! OpenHerd's MCP server in each CLI, what `launch` runs in the box, and the terminal's bar.

use serde_json::Value;

use super::{BoxCmd, KEY, PLACEHOLDER, URL, agent, box_cmds, failed, recording, starts};
use crate::agents::save_meta;
use crate::paths::with_state;
use crate::run::{WORK, said, with_fake};
use crate::sandbox::BOX_BIN;
use crate::sandbox::launch::{folder_token, launch, mcp_commands, put_facts, put_token, relaunch};
use crate::sandbox::session::Cfg;

#[test]
fn claude_code_keeps_its_own_placeholder_for_its_folder_the_header_last() {
    let claude = mcp_commands("claude", URL, PLACEHOLDER, true);
    assert!(starts(&claude[0], &["claude", "mcp", "remove"]));
    assert!(claude[1].contains(&"-s".into()) && claude[1].contains(&"local".into()));
    assert_eq!(
        claude[1][claude[1].len() - 2..],
        [
            "--header".to_string(),
            format!("Authorization: Bearer {PLACEHOLDER}")
        ]
    );
    assert!(claude[1].contains(&URL.into()));
}

#[test]
fn codex_and_grok_read_the_key_from_openherd_token_and_hold_no_agents_key() {
    let codex = mcp_commands("codex", URL, PLACEHOLDER, true);
    let want = [
        "codex",
        "mcp",
        "add",
        "openherd",
        "--url",
        URL,
        "--bearer-token-env-var",
        "OPENHERD_TOKEN",
    ];
    assert_eq!(codex, vec![want.map(String::from).to_vec()]);
    let grok = mcp_commands("grok", URL, PLACEHOLDER, true);
    assert_eq!(grok.len(), 1);
    assert!(grok[0].contains(&"Authorization: Bearer ${OPENHERD_TOKEN}".into()));
    assert_eq!(
        grok[0][grok[0].len() - 2..],
        ["openherd".to_string(), URL.into()]
    );
    let shared: Vec<String> = codex.iter().chain(&grok).map(|c| c.join(" ")).collect();
    assert!(!shared.iter().any(|c| c.contains(PLACEHOLDER)));
}

#[test]
fn antigravity_gets_the_server_only_as_the_only_one_in_the_box() {
    let alone = mcp_commands("antigravity", URL, PLACEHOLDER, true);
    assert_eq!(alone[0], ["agy", "mcp", "remove", "openherd"]);
    assert!(starts(&alone[1], &["agy", "mcp", "add", "-H"]));
    assert!(alone[1][4].contains(PLACEHOLDER));
    assert_eq!(
        alone[1][alone[1].len() - 2..],
        ["openherd".to_string(), URL.into()]
    );
    // With another in the box: no server, so neither speaks as the other.
    assert_eq!(
        mcp_commands("antigravity", URL, PLACEHOLDER, false),
        vec![vec!["agy", "mcp", "remove", "openherd"]]
    );
}

#[test]
fn copilot_and_opencode_get_it_elsewhere_and_no_key_gets_none() {
    assert!(mcp_commands("copilot", URL, PLACEHOLDER, true).is_empty());
    assert!(mcp_commands("opencode", URL, PLACEHOLDER, true).is_empty());
    assert!(mcp_commands("claude", "", "", true).is_empty());
}

/// What `launch` ran in the box for an agent whose folder holds `token`, with other agents
/// running `others`, and the terminal's settings.
fn launched(cli: &str, token: &'static str, others: &[&str]) -> (Vec<BoxCmd>, Cfg) {
    with_state(|_| {
        let me = agent("quick-otter-12", cli);
        save_meta(&me).unwrap();
        for (i, other) in others.iter().enumerate() {
            save_meta(&agent(&format!("other-{i}"), other)).unwrap();
        }
        let (ran, fake) = recording(move |args| {
            if args.contains(&"cat") {
                return if token.is_empty() {
                    failed("No such file")
                } else {
                    said(token)
                };
            }
            said("")
        });
        with_fake(fake, || launch(&me, Some("hello"))).unwrap();
        let cmds = box_cmds(&ran);
        let tmux = cmds
            .iter()
            .find(|(_, c)| starts(c, &["tmux", "-u", "new-session"]))
            .unwrap();
        let cfg = serde_json::from_str(tmux.1.last().unwrap()).unwrap();
        (cmds, cfg)
    })
}

#[test]
fn the_cli_starts_after_its_server_is_added_in_its_folder() {
    let (cmds, cfg) = launched("claude", PLACEHOLDER, &[]);
    let seed = cmds
        .iter()
        .find(|(_, c)| starts(c, &[BOX_BIN, "box", "seed"]))
        .unwrap();
    assert_eq!(
        seed.1.last().unwrap(),
        URL,
        "the box's settings get the MCP address"
    );
    let adds: Vec<usize> = (0..cmds.len())
        .filter(|&i| starts(&cmds[i].1, &["claude", "mcp"]))
        .collect();
    assert_eq!(adds.len(), 2);
    let folder = format!("{WORK}/quick-otter-12");
    assert!(
        adds.iter()
            .all(|&i| cmds[i].0.as_deref() == Some(folder.as_str()))
    );
    let tmux = cmds
        .iter()
        .position(|(_, c)| starts(c, &["tmux", "-u", "new-session"]))
        .unwrap();
    assert!(adds[1] < tmux, "then the CLI starts");
    assert_eq!(cfg.mcp, URL, "told where the server is");
    assert_eq!(
        (cfg.text.as_deref(), cfg.title.as_str()),
        (Some("hello"), "Claude Code")
    );
    let words = &cmds[tmux].1;
    assert!(starts(
        &words[words.len() - 4..],
        &[BOX_BIN, "box", "session"]
    ));
}

#[test]
fn a_real_key_is_never_written_into_a_config() {
    let (cmds, cfg) = launched("claude", KEY, &[]);
    assert!(!cmds.iter().any(|(_, c)| starts(c, &["claude", "mcp"])));
    assert_eq!(cfg.mcp, "");
    let (_, cfg) = launched("claude", "", &[]);
    assert_eq!(cfg.mcp, "", "no key yet: no server");
}

#[test]
fn two_antigravity_agents_none_gets_the_server() {
    let (cmds, _) = launched("antigravity", PLACEHOLDER, &["antigravity"]);
    assert!(!cmds.iter().any(|(_, c)| starts(c, &["agy", "mcp", "add"])));
    let (cmds, _) = launched("antigravity", PLACEHOLDER, &["claude"]);
    assert!(cmds.iter().any(|(_, c)| starts(c, &["agy", "mcp", "add"])));
}

#[test]
fn a_cli_that_cant_start_says_why() {
    with_state(|_| {
        let meta = agent("quick-otter-12", "codex");
        let fake = Box::new(|args: &[&str], _: Option<&str>| {
            if args.contains(&"new-session") {
                failed("no server running")
            } else {
                said("")
            }
        });
        let e = with_fake(fake, || launch(&meta, None)).unwrap_err();
        assert_eq!(
            crate::fail::said(&e),
            "Couldn't start Codex in the box: no server running"
        );
    });
}

#[test]
fn the_folders_key_is_read_and_given() {
    let fake = Box::new(|args: &[&str], _: Option<&str>| {
        if args.contains(&"cat") {
            said(&format!("{PLACEHOLDER}\n"))
        } else {
            said("")
        }
    });
    let mut meta = agent("quick-otter-12", "claude");
    assert_eq!(with_fake(fake, || folder_token(&meta)), PLACEHOLDER);
    let gone = Box::new(|_: &[&str], _: Option<&str>| failed("No such file"));
    assert_eq!(with_fake(gone, || folder_token(&meta)), "");
    let (ran, fake) = recording(|_| said(""));
    with_fake(fake, || put_token(&mut meta, PLACEHOLDER)).unwrap();
    assert_eq!(meta.key.as_deref(), Some(PLACEHOLDER));
    let cmds = box_cmds(&ran);
    let words = &cmds[0].1;
    assert!(starts(words, &["sh", "-c"]) && words[2].contains("umask 077"));
    assert_eq!(
        words[3..],
        [
            "sh".to_string(),
            format!("{WORK}/quick-otter-12/.openherd"),
            PLACEHOLDER.into()
        ]
    );
}

#[test]
fn the_terminals_settings_read_without_their_session_or_text() {
    let cfg: Cfg = serde_json::from_str(
        r#"{"agent":"copilot","folder":"/f","name":"n","title":"Copilot","mcp":"u"}"#,
    )
    .unwrap();
    assert_eq!((cfg.session.as_str(), cfg.text.as_deref()), ("", None));
    let text = serde_json::to_string(&Cfg {
        text: Some("hi".into()),
        ..cfg
    })
    .unwrap();
    let keys: Vec<String> = serde_json::from_str::<serde_json::Map<String, Value>>(&text)
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(keys.len(), 7);
}

/// A listener holds the agent's record from when it started: what the person chose since counts.
#[test]
fn an_agent_starts_with_the_model_its_record_has_now() {
    with_state(|_| {
        let before = agent("quick-otter-12", "claude");
        let mut now = before.clone();
        now.model.model = Some("opus".into());
        save_meta(&now).unwrap();
        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || launch(&before, None)).unwrap();
        let cmds = box_cmds(&ran);
        let start = cmds.last().unwrap();
        let cfg: Cfg = serde_json::from_str(start.1.last().unwrap()).unwrap();
        assert_eq!(cfg.model, now.model);
    });
}

#[test]
fn what_the_agent_is_told_is_where_its_app_reads_it() {
    let me = agent("quick-otter-12", "claude");
    let (ran, fake) = recording(|_| said(""));
    with_fake(fake, || put_facts(&me, "You're quick-otter-12.")).unwrap();
    let words = &box_cmds(&ran)[0].1;
    assert!(starts(words, &["sh", "-c"]));
    assert!(words[2].contains("AGENTS.md") && words[2].contains("CLAUDE.md"));
    let folder = format!("{WORK}/quick-otter-12");
    assert_eq!(
        words[3..],
        ["sh", folder.as_str(), "You're quick-otter-12."].map(String::from)
    );
    let (_, full) = recording(|_| failed("No space left"));
    let e = with_fake(full, || put_facts(&me, "x")).unwrap_err();
    assert!(e.to_string().contains("No space left"), "{e}");
}

/// Reopening an agent's app: its terminal stops only once the new one is readied, which goes on
/// with its conversation hearing nothing new, and no reopen waits for it after.
#[test]
fn a_relaunch_stops_the_old_terminal_once_the_new_one_is_ready() {
    with_state(|_| {
        let me = agent("quick-otter-12", "codex");
        save_meta(&me).unwrap();
        std::fs::write(crate::listen::reopen_file(&me.name), "").unwrap();
        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || relaunch(&me, None)).unwrap();
        let cmds = box_cmds(&ran);
        let at = |words: &[&str]| cmds.iter().position(|(_, c)| starts(c, words)).unwrap();
        let seed = at(&[BOX_BIN, "box", "seed"]);
        let kill = at(&["tmux", "kill-session", "-t", "quick-otter-12"]);
        let new = at(&["tmux", "-u", "new-session"]);
        assert!(seed < kill && kill < new, "{cmds:?}");
        let cfg: Cfg = serde_json::from_str(cmds[new].1.last().unwrap()).unwrap();
        assert_eq!(cfg.text, None);
        assert!(!crate::listen::reopen_file(&me.name).exists());
    });
}

#[test]
fn a_relaunch_starts_the_new_terminal_once_the_old_ones_cli_has_quit() {
    with_state(|_| {
        let me = agent("quick-otter-12", "antigravity");
        save_meta(&me).unwrap();
        let checks = std::cell::Cell::new(0);
        let (ran, fake) = recording(move |args| match args.get(5..).unwrap_or_default() {
            ["tmux", "display", ..] => said("41\n"),
            ["pgrep", "-P", "41"] => said("42\n"),
            ["ps", "-p", "42"] => {
                checks.set(checks.get() + 1);
                if checks.get() < 3 {
                    said("")
                } else {
                    failed("")
                }
            }
            _ => said(""),
        });
        with_fake(fake, || relaunch(&me, None)).unwrap();
        let cmds = box_cmds(&ran);
        let all = |words: &[&str]| -> Vec<usize> {
            (0..cmds.len())
                .filter(|&i| starts(&cmds[i].1, words))
                .collect()
        };
        let kill = all(&["tmux", "kill-session"]);
        let looks = all(&["ps", "-p", "42"]);
        let new = all(&["tmux", "-u", "new-session"]);
        assert_eq!(looks.len(), 3, "{cmds:?}");
        assert!(kill[0] < looks[0] && looks[2] < new[0], "{cmds:?}");
    });
}
