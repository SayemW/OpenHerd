//! OpenHerd's MCP server in each CLI, and what `launch` runs in the box (`mcp_check.py`), as the
//! agent's own user, and the terminal's bar.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::Value;

use super::{BoxCmd, KEY, PLACEHOLDER, URL, agent, box_cmds, box_users, failed, recording, starts};
use crate::agents::{save_meta, try_meta};
use crate::paths::with_state;
use crate::run::{Out, WORK, said, with_fake};
use crate::sandbox::BOX_BIN;
use crate::sandbox::launch::{folder_token, launch, mcp_commands, put_token, status_bar};
use crate::sandbox::session::Cfg;

/// The user the setup container gives the agent in these checks.
const UID: &str = "2001:2001";

#[test]
fn no_cli_is_given_the_agents_key_in_its_words() {
    let claude = mcp_commands("claude", URL);
    assert!(starts(&claude[0], &["claude", "mcp", "remove"]));
    assert!(claude[1].contains(&"-s".into()) && claude[1].contains(&"local".into()));
    assert_eq!(
        claude[1][claude[1].len() - 2..],
        [
            "--header".to_string(),
            "Authorization: Bearer ${OPENHERD_TOKEN}".into()
        ]
    );
    let codex = mcp_commands("codex", URL);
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
    let grok = mcp_commands("grok", URL);
    assert!(grok[0].contains(&"Authorization: Bearer ${OPENHERD_TOKEN}".into()));
    assert_eq!(
        grok[0][grok[0].len() - 2..],
        ["openherd".to_string(), URL.into()]
    );
}

#[test]
fn antigravity_copilot_and_opencode_get_it_elsewhere_and_no_key_gets_none() {
    for cli in ["antigravity", "copilot", "opencode"] {
        assert!(mcp_commands(cli, URL).is_empty(), "{cli}");
    }
    assert!(mcp_commands("claude", "").is_empty());
}

/// A box for `launch`: the setup container gives `UID`, the agent's folder holds `token` (a
/// placeholder the gate keeps in `keys/`, if it's one), and what went in on each command's input.
fn the_box(token: &'static str, moved: bool, input: Rc<RefCell<Vec<String>>>) -> crate::run::Fake {
    let (_, fake) = recording(move |args| answer(args, token, moved));
    Box::new(move |args, given| {
        if let Some(text) = given {
            input.borrow_mut().push(text.to_string());
        }
        fake(args, given)
    })
}

fn answer(args: &[&str], token: &str, moved: bool) -> Out {
    if starts_with(args, &["docker", "run", "--rm"]) {
        let moved = if moved { "moved quick-otter-12\n" } else { "" };
        return said(&format!("{moved}uid quick-otter-12 2001\n"));
    }
    if args.contains(&"users") {
        return said("ready quick-otter-12\n");
    }
    if args.contains(&"cat") {
        return if token.is_empty() {
            failed("No such file")
        } else {
            said(token)
        };
    }
    said("")
}

fn starts_with(args: &[&str], words: &[&str]) -> bool {
    args.len() >= words.len() && args.iter().zip(words).all(|(a, w)| a == w)
}

/// What `launch` ran for an agent whose folder holds `token`, the terminal's settings, and who
/// each command ran as.
fn launched(cli: &str, token: &'static str) -> (Vec<BoxCmd>, Cfg, Vec<String>) {
    with_state(|_| {
        let me = agent("quick-otter-12", cli);
        save_meta(&me).unwrap();
        let (ran, fake) = recording(move |args| answer(args, token, false));
        with_fake(fake, || launch(&me, Some("hello"))).unwrap();
        let cmds = box_cmds(&ran);
        let users = box_users(&ran);
        let tmux = cmds
            .iter()
            .find(|(_, c)| starts(c, &["tmux", "-u", "new-session"]))
            .unwrap();
        let cfg = serde_json::from_str(tmux.1.last().unwrap()).unwrap();
        let ran_with: Vec<String> = ran.borrow().iter().map(|a| a.join(" ")).collect();
        assert!(
            !ran_with.iter().any(|a| a.contains(PLACEHOLDER)),
            "no key in any command's words"
        );
        assert_eq!(try_meta("quick-otter-12").unwrap().uid, Some(2001), "kept");
        (cmds, cfg, users)
    })
}

#[test]
fn the_agent_gets_its_own_user_and_everything_of_its_runs_as_it() {
    let (cmds, _, users) = launched("claude", PLACEHOLDER);
    let named = cmds
        .iter()
        .position(|(_, c)| c.contains(&"users".to_string()))
        .unwrap();
    assert_eq!(users[named], "root", "the box names its user, as root");
    for (i, user) in users.iter().enumerate().filter(|(i, _)| *i != named) {
        assert_eq!(user, UID, "{:?}", cmds[i].1);
    }
}

#[test]
fn the_cli_starts_after_its_server_is_added_in_its_folder() {
    let (cmds, cfg, _) = launched("claude", PLACEHOLDER);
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
fn its_sign_ins_and_git_name_go_in_its_own_home() {
    let (cmds, _, _) = launched("codex", PLACEHOLDER);
    let puts: Vec<&String> = cmds
        .iter()
        .filter(|(_, c)| starts(c, &["sh", "-c"]) && c[2].contains("$HOME/$1"))
        .map(|(_, c)| c.last().unwrap())
        .collect();
    assert_eq!(puts, [".gitconfig", ".codex/auth.json"]);
}

#[test]
fn a_real_key_is_never_written_into_a_config() {
    let (cmds, cfg, _) = launched("claude", KEY);
    assert!(!cmds.iter().any(|(_, c)| starts(c, &["claude", "mcp"])));
    assert_eq!(cfg.mcp, "");
    let (_, cfg, _) = launched("claude", "");
    assert_eq!(cfg.mcp, "", "no key yet: no server");
}

#[test]
fn a_moved_agent_gets_a_new_placeholder_in_its_record_and_folder() {
    with_state(|dir| {
        let mut me = agent("quick-otter-12", "claude");
        me.key = Some(PLACEHOLDER.into());
        save_meta(&me).unwrap();
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(dir.join("keys").join(PLACEHOLDER), KEY).unwrap();
        let input = Rc::new(RefCell::new(Vec::new()));
        let fake = the_box(PLACEHOLDER, true, Rc::clone(&input));
        with_fake(fake, || launch(&me, None)).unwrap();
        let new = try_meta("quick-otter-12").unwrap().key.unwrap();
        assert!(new.starts_with("herd_gate_") && new != PLACEHOLDER);
        assert_eq!(
            std::fs::read_to_string(dir.join("keys").join(&new)).unwrap(),
            KEY,
            "the gate has the same key under it"
        );
        assert!(
            !dir.join("keys").join(PLACEHOLDER).exists(),
            "and not the old one"
        );
        assert!(
            input.borrow().contains(&format!("{new}\n")),
            "its folder gets it, on a command's input"
        );
    });
}

#[test]
fn an_agent_set_up_already_isnt_set_up_again() {
    with_state(|_| {
        let mut me = agent("quick-otter-12", "codex");
        me.uid = Some(2001);
        save_meta(&me).unwrap();
        let (ran, fake) = recording(|args| answer(args, PLACEHOLDER, false));
        with_fake(fake, || launch(&me, None)).unwrap();
        assert!(!ran.borrow().iter().any(|a| starts(a, &["docker", "run"])));
    });
}

#[test]
fn the_bar_has_homes_tabs_and_f1_goes_back_to_home() {
    let (cmds, _, _) = launched("codex", PLACEHOLDER);
    let set: Vec<&Vec<String>> = cmds
        .iter()
        .map(|(_, c)| c)
        .filter(|c| starts(c, &["tmux", "set-option"]))
        .collect();
    assert_eq!(set.len(), 6);
    assert!(set.iter().all(|c| c[3] == "quick-otter-12"));
    for key in ["F1", "MouseDown1StatusLeft"] {
        let bind = ["tmux", "bind-key", "-n", key, "detach-client"]
            .map(String::from)
            .to_vec();
        assert!(cmds.iter().any(|(_, c)| *c == bind), "{key} detaches");
    }
}

#[test]
fn a_cli_that_cant_start_says_why() {
    with_state(|_| {
        let meta = agent("quick-otter-12", "codex");
        save_meta(&meta).unwrap();
        let fake = Box::new(|args: &[&str], _: Option<&str>| {
            if args.contains(&"new-session") {
                failed("no server running")
            } else {
                answer(args, "", false)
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
fn an_agent_the_box_cant_give_a_user_doesnt_start() {
    with_state(|_| {
        let meta = agent("quick-otter-12", "codex");
        save_meta(&meta).unwrap();
        let (ran, fake) = recording(|args| {
            if args.contains(&"run") {
                said("problem quick-otter-12 folder\n")
            } else {
                said("")
            }
        });
        let e = with_fake(fake, || launch(&meta, None)).unwrap_err();
        assert!(crate::fail::said(&e).contains("quick-otter-12 folder"));
        assert!(
            !ran.borrow()
                .iter()
                .any(|a| a.contains(&"new-session".into()))
        );
    });
}

#[test]
fn the_folders_key_is_read_and_given_on_its_input() {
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
    let input = Rc::new(RefCell::new(Vec::new()));
    let fake = the_box("", false, Rc::clone(&input));
    let (ran, rec) = recording(|_| said(""));
    let both: crate::run::Fake = Box::new(move |a, t| {
        rec(a, t);
        fake(a, t)
    });
    with_fake(both, || put_token(&mut meta, PLACEHOLDER)).unwrap();
    assert_eq!(meta.key.as_deref(), Some(PLACEHOLDER));
    let cmds = box_cmds(&ran);
    let words = &cmds[0].1;
    assert!(starts(words, &["sh", "-c"]) && words[2].contains("umask 077"));
    assert_eq!(
        words[3..],
        ["sh".to_string(), format!("{WORK}/quick-otter-12/.openherd")]
    );
    assert_eq!(*input.borrow(), [format!("{PLACEHOLDER}\n")]);
}

#[test]
fn the_bar_names_the_cli_agent_and_project_with_no_format_left() {
    let mut meta = agent("calm#kiwi", "grok");
    meta.project = "game #1".into();
    let bar: std::collections::HashMap<_, _> = status_bar(&meta).into_iter().collect();
    assert_eq!(bar["status-left"], "#[bold] OpenHerd #[nobold] F1 Home ");
    assert_eq!(bar["window-status-format"], " F2 Grok Build ");
    assert!(bar["window-status-current-format"].ends_with(" F2 Grok Build "));
    assert_eq!(
        bar["status-right"],
        " calmkiwi in game 1 · closing this window stops it "
    );
}

#[test]
fn the_terminals_settings_read_as_python_wrote_them() {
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
