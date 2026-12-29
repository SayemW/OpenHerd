//! `openherd wait`: it ends when its own agent needs someone, says each thing once, and has the
//! agent looked at once an hour, if it did anything.

use std::fmt::Write as _;

use super::super::clock::{self, Fake};
use super::super::codex::{Chat, program_on};
use super::super::waiting::{told_at, told_file, until, wait_for};
use super::{ASKS, IDLE, RAN_OUT, meta};
use crate::agents::{Meta, meta_file, save_meta};
use crate::paths::with_state;
use crate::run::{BOX, Out, said, with_fake};

/// The screen of an agent at work, at a time: its app counts the seconds.
fn busy(at: f64) -> String {
    format!("✻ Thinking… ({at}s · esc to interrupt)\n")
}

/// Waits for `agent` from `at` on: when it ended, and what it said. `shows` is what the box's
/// terminals show at a time, each with what its agent asked. The agent leaves a day on.
fn wait(
    agent: &Meta,
    at: f64,
    shows: impl Fn(f64) -> Vec<(&'static str, String, &'static str)> + 'static,
) -> (f64, String) {
    save_meta(agent).unwrap();
    let file = meta_file(&agent.name);
    let answer = move |args: &[&str], _: Option<&str>| {
        let now = clock::now();
        if now > at + 86_400.0 {
            let _ = std::fs::remove_file(&file);
        }
        let ["docker", "exec", .., mark, _] = args else {
            return said("");
        };
        assert!(args.contains(&BOX));
        let mut out = String::new();
        for (name, screen, asks) in shows(now) {
            write!(out, "{mark}{name}\n{screen}{mark}\n{asks}").unwrap();
        }
        said(&out)
    };
    with_fake(Box::new(answer), || {
        clock::on(Fake::at(at), || {
            let said = until(agent);
            (clock::now() - at, said)
        })
    })
}

#[test]
fn it_ends_at_once_for_its_own_agents_question_and_says_it_once() {
    with_state(|_| {
        let agent = meta("x");
        let shows = |at: f64| {
            let mine = if at < 1000.0 { "" } else { "Phones too?\n" };
            vec![
                ("merry-plum-84", busy(at), "Another agent's question?\n"),
                ("quick-otter-12", busy(at), mine),
            ]
        };
        let (took, said) = wait(&agent, 900.0, shows);
        assert!((100.0..=105.0).contains(&took), "{took}");
        assert!(said.contains("Phones too?") && said.contains("openherd say quick-otter-12"));
        assert!(!said.contains("Another"), "{said}");
        // The next wait doesn't say it again, until no one has answered for an hour.
        let (took, said) = wait(&agent, 1010.0, shows);
        assert!((3500.0..=3600.0).contains(&took), "{took}");
        assert!(said.contains("Phones too?"));
        // Answered, and then asked again: it's told again.
        let again = |at: f64| {
            let asks = if at < 5000.0 { "" } else { "Phones too?\n" };
            vec![("quick-otter-12", busy(at), asks)]
        };
        let (took, _) = wait(&agent, 4900.0, again);
        assert!((100.0..=105.0).contains(&took), "{took}");
    });
}

#[test]
fn it_ends_for_what_the_agents_app_shows_once_that_lasts() {
    for (app, screen, says) in [
        ("claude", ASKS, "openherd press quick-otter-12 KEY"),
        ("opencode", RAN_OUT, "usage has run out"),
    ] {
        with_state(|_| {
            let agent = Meta {
                agent: app.into(),
                ..meta("x")
            };
            let (took, said) = wait(&agent, 0.0, move |_| {
                vec![("quick-otter-12", screen.into(), "")]
            });
            assert!((15.0..=20.0).contains(&took), "{app}: {took}");
            assert!(said.contains(says), "{said}");
        });
    }
    with_state(|_| {
        // An agent's own words that look like a menu, and pass.
        let list = |at: f64| {
            let text = "I'd do it so:\n1. Yes, keep the name\n".to_string();
            let screen = if (100.0..106.0).contains(&at) {
                text
            } else {
                IDLE.into()
            };
            vec![("quick-otter-12", screen, "")]
        };
        let (took, said) = wait(&meta("x"), 0.0, list);
        assert!(took >= 3600.0, "{took}: {said}");
    });
}

#[test]
fn it_ends_for_an_agent_that_stopped_but_not_for_a_restart() {
    with_state(|_| {
        let (took, said) = wait(&meta("x"), 0.0, |at| {
            let restart = (50.0..110.0).contains(&at);
            let runs = at < 500.0 && !restart;
            let on = runs.then(|| ("quick-otter-12", busy(at), ""));
            on.into_iter().collect()
        });
        assert!((620.0..=625.0).contains(&took), "{took}");
        assert!(said.contains("terminal stopped"), "{said}");
    });
}

#[test]
fn it_ends_for_an_agent_that_stands_still_at_work() {
    with_state(|_| {
        let (took, said) = wait(&meta("x"), 0.0, |at| {
            vec![("quick-otter-12", busy(at.min(200.0)), "")]
        });
        assert!((800.0..=805.0).contains(&took), "{took}");
        assert!(said.contains("hasn't changed for 10 minutes"), "{said}");
    });
}

#[test]
fn an_agent_is_looked_at_once_an_hour_while_it_does_something() {
    with_state(|_| {
        let agent = meta("x");
        // At work for an hour and a half, then idle.
        let shows = |at: f64| {
            let screen = if at < 5400.0 { busy(at) } else { IDLE.into() };
            vec![("quick-otter-12", screen, "")]
        };
        let (took, said) = wait(&agent, 0.0, shows);
        assert!((3600.0..=3605.0).contains(&took), "{took}");
        assert!(said.contains("at work, and needs nothing"), "{said}");
        // The hour goes on between waits.
        let (took, said) = wait(&agent, 3900.0, shows);
        assert!((3300.0..=3310.0).contains(&took), "{took}");
        assert!(said.contains("waiting for messages"), "{said}");
        // Nothing new since: no one is woken, until it leaves.
        let (took, said) = wait(&agent, 7300.0, shows);
        assert!(took > 86_000.0 && said.contains("left p"), "{took}: {said}");
    });
}

/// The computer sleeps for an hour while the agent works: its terminal stood still with it.
#[test]
fn an_agent_isnt_stuck_because_the_computer_slept() {
    with_state(|_| {
        let agent = meta("x");
        save_meta(&agent).unwrap();
        let clock = Fake::at(0.0);
        let sleeper = std::sync::Arc::clone(&clock);
        let slept = std::cell::Cell::new(false);
        let file = meta_file(&agent.name);
        let answer = move |args: &[&str], _: Option<&str>| {
            let now = clock::now();
            if now > 100.0 && !slept.replace(true) {
                sleeper.advance(1800.0);
            }
            if now > 2000.0 {
                let _ = std::fs::remove_file(&file);
            }
            let ["docker", "exec", .., mark, _] = args else {
                return said("");
            };
            let screen = busy(if now < 1950.0 { now.min(100.0) } else { now });
            said(&format!("{mark}quick-otter-12\n{screen}{mark}\n"))
        };
        let told = with_fake(Box::new(answer), || clock::on(clock, || until(&agent)));
        assert!(told.contains("left p"), "{told}");
    });
}

/// What `openherd wait` did in a Codex chat for an agent that asks something: how it ended, and
/// what it ran `codex` with. `codex` is what Codex answers to that.
fn in_codex(codex: impl Fn(&[&str]) -> Out + 'static) -> (Result<(), String>, Vec<Vec<String>>) {
    let agent = meta("x");
    save_meta(&agent).unwrap();
    let ran = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let runs = std::rc::Rc::clone(&ran);
    let answer = move |args: &[&str], _: Option<&str>| match args {
        ["codex", rest @ ..] => {
            let words = rest.iter().map(ToString::to_string).collect();
            runs.borrow_mut().push(words);
            codex(rest)
        }
        ["docker", "exec", .., mark, _] => said(&format!(
            "{mark}quick-otter-12\n{IDLE}{mark}\nPhones too?\n"
        )),
        _ => said(""),
    };
    let chat = Chat {
        id: "0198-chat".into(),
        program: "codex".into(),
    };
    let ended = with_fake(Box::new(answer), || {
        clock::on(Fake::at(0.0), || wait_for(&agent, Some(&chat)))
    });
    (ended.map_err(|e| e.to_string()), ran.take())
}

/// What a Codex with `codex queue` says of it.
const QUEUE_HELP: &str = "Usage: codex queue [OPTIONS] --thread <THREAD> --message <TEXT>";

#[test]
fn in_codex_it_puts_what_it_says_in_the_chat_it_came_from() {
    with_state(|_| {
        let (ended, ran) = in_codex(|_| said(QUEUE_HELP));
        assert_eq!(ended, Ok(()));
        let [_, queued] = &ran[..] else {
            panic!("{ran:?}")
        };
        assert_eq!(queued[..4], ["queue", "--thread", "0198-chat", "--message"]);
        let text = &queued[4];
        assert!(text.contains("Phones too?") && text.contains("openherd say quick-otter-12"));
        assert!(text.starts_with("From openherd wait, not from your person"));
        assert!(told_at("quick-otter-12", "Phones too?").is_some());
    });
}

#[test]
fn a_codex_that_takes_no_messages_is_told_so_at_once() {
    with_state(|_| {
        // One from before `codex queue` shows its own help, and ends well.
        let (ended, ran) = in_codex(|_| said("Usage: codex [OPTIONS] [PROMPT]"));
        assert!(ended.unwrap_err().contains("openherd status"));
        assert_eq!(ran.len(), 1, "{ran:?}");
        assert!(!told_file("quick-otter-12").exists());
    });
}

#[test]
fn a_question_that_didnt_reach_the_chat_is_told_again() {
    with_state(|_| {
        let (ended, _) = in_codex(|args| match args {
            ["queue", "--help"] => said(QUEUE_HELP),
            _ => Out {
                code: 1,
                stderr: "no such session".into(),
                ..Out::default()
            },
        });
        let why = ended.unwrap_err();
        assert!(why.contains("no such session") && why.contains("openherd status"));
        assert!(told_at("quick-otter-12", "Phones too?").is_none());
    });
}

#[test]
fn a_command_of_claude_code_is_in_no_codex_chat() {
    let chat = |set: &[(&str, &str)]| {
        let var = |name: &str| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.into());
        Chat::of(var).map(|chat| chat.id)
    };
    let codex = ("CODEX_THREAD_ID", "0198-chat");
    assert_eq!(chat(&[codex]).as_deref(), Some("0198-chat"));
    assert_eq!(chat(&[codex, ("CLAUDECODE", "1")]), None);
    assert_eq!(chat(&[("CODEX_THREAD_ID", "")]), None);
    assert_eq!(chat(&[]), None);
}

#[test]
fn a_codex_that_came_with_its_desktop_app_is_found() {
    with_state(|home| {
        let codex = home.join("codex-cli");
        let program = codex.join(format!("bin/codex{}", std::env::consts::EXE_SUFFIX));
        let path = std::env::join_paths([home.join("bin"), codex.join("codex-path")]).unwrap();
        assert_eq!(program_on(&path), None);
        std::fs::create_dir_all(codex.join("bin")).unwrap();
        std::fs::write(&program, "").unwrap();
        let found = program_on(&path).map(std::path::PathBuf::from);
        assert_eq!(found, Some(program));
    });
}
