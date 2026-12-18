//! The person's commands (`say`, `leave`, `stop`, `status`), the agent's key, and leaving on
//! OpenHerd. Python: `listener_check.py`, "the record's placeholder wins over the box's" to
//! "leaving: OpenHerd out of reach".

use serde_json::json;

use super::super::commands::{agent_status, free, leave, say, stop_all, wait_idle};
use super::stub::{Stub, ok};
use super::{ASKS, BUSY, IDLE, RAN_OUT, boxed, in_test, meta};
use crate::agents::{Meta, agent_key, left_file, meta_file, save_meta};
use crate::fail::said;
use crate::leaving::leave_project;
use crate::paths::{path, with_state};

/// Gives the agent a key: its placeholder in its record, the real one kept for the gate.
fn with_key(agent: &mut Meta) {
    let placeholder = format!("herd_gate_{}", "a".repeat(32));
    std::fs::create_dir_all(path(&["keys"])).unwrap();
    std::fs::write(path(&["keys", &placeholder]), "herd_real_from_record").unwrap();
    agent.key = Some(placeholder);
}

#[test]
fn the_records_placeholder_wins_over_the_box_copy() {
    with_state(|_| {
        let the_box = boxed(&[]);
        let from_box = format!("herd_gate_{}", "b".repeat(32));
        the_box.lock().unwrap().token.clone_from(&from_box);
        std::fs::create_dir_all(path(&["keys"])).unwrap();
        std::fs::write(path(&["keys", &from_box]), "herd_real_from_box").unwrap();
        let mut kept = meta("x");
        with_key(&mut kept);
        let key = in_test(&the_box, 0.0, || agent_key(&kept));
        assert_eq!(
            key.as_deref(),
            Some("herd_real_from_record"),
            "the record's placeholder wins over the box's, which the agent could change"
        );
    });
}

#[test]
fn leaving_is_done_unless_openherd_cant_be_reached() {
    let stub = Stub::start();
    let agent = meta(&stub.site);
    for (status, off, what) in [
        (200, true, "OpenHerd took it off"),
        (404, true, "no such project"),
        (500, false, "OpenHerd failed"),
        (403, false, "OpenHerd refused"),
    ] {
        stub.answer(vec![(status, Some(json!({})))]);
        assert_eq!(
            leave_project(&agent, "key"),
            off,
            "leaving: {what} -> off is {off}"
        );
    }
    assert!(
        stub.paths()
            .iter()
            .all(|p| p == "POST /v1/projects/p/leave")
    );
    let away = meta("http://127.0.0.1:9");
    assert!(
        !leave_project(&away, "key"),
        "leaving: OpenHerd out of reach -> not off, so the person is told to try again"
    );
}

#[test]
fn the_persons_words_are_typed_once_the_agent_is_idle() {
    with_state(|_| {
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        in_test(&the_box, 0.0, || say(&meta("x"), "What's next?", true)).unwrap();
        assert_eq!(the_box.lock().unwrap().typed(), ["What's next?"]);
        let the_box = boxed(&[("quick-otter-12", ASKS)]);
        let e = in_test(&the_box, 0.0, || say(&meta("x"), "Hi", false)).unwrap_err();
        assert!(said(&e).starts_with("quick-otter-12 is asking you something in its terminal."));
        let the_box = boxed(&[("quick-otter-12", BUSY)]);
        let e = in_test(&the_box, 0.0, || say(&meta("x"), "Hi", false)).unwrap_err();
        assert!(said(&e).contains("has been working for 10 minutes"));
        assert!(the_box.lock().unwrap().typed().is_empty());
    });
}

#[test]
fn an_agent_is_free_when_its_terminal_runs_idle() {
    let agent = meta("x");
    for (screens, is_free) in [
        (vec![("quick-otter-12", IDLE)], true),
        (vec![("quick-otter-12", BUSY)], false),
        (vec![("quick-otter-12", ASKS)], false),
        (vec![], false),
    ] {
        let the_box = boxed(&screens);
        assert_eq!(
            in_test(&the_box, 0.0, || free(&agent)),
            is_free,
            "{screens:?}"
        );
    }
    let the_box = boxed(&[("quick-otter-12", IDLE)]);
    the_box.lock().unwrap().quiet = Some(3);
    let screen = in_test(&the_box, 0.0, || wait_idle(&agent, 10.0, 20.0));
    assert_eq!(screen, None, "someone typing in it for the 10 s it waited");
}

#[test]
fn leaving_asks_a_free_agent_then_takes_it_off() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({}))]);
        let mut agent = meta(&stub.site);
        with_key(&mut agent);
        save_meta(&agent).unwrap();
        let lock = crate::listen::lock_file("quick-otter-12");
        std::fs::write(&lock, "").unwrap();
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        in_test(&the_box, 0.0, || leave(Some("quick-otter-12"))).unwrap();
        assert_eq!(the_box.lock().unwrap().typed(), ["Leave the project."]);
        assert_eq!(stub.paths(), ["POST /v1/projects/p/leave"]);
        assert!(left_file("quick-otter-12").exists() && !meta_file("quick-otter-12").exists());
        assert!(!lock.exists(), "nothing of it stays in agents/");
        let killed = the_box
            .lock()
            .unwrap()
            .ran_with(&["kill-session", "quick-otter-12"]);
        assert_eq!(killed.len(), 1, "its terminal is stopped");
    });
}

#[test]
fn leaving_out_of_reach_stops_the_terminal_and_says_to_try_again() {
    with_state(|_| {
        let mut agent = meta("http://127.0.0.1:9");
        with_key(&mut agent);
        save_meta(&agent).unwrap();
        let the_box = boxed(&[("quick-otter-12", BUSY)]);
        let e = in_test(&the_box, 0.0, || leave(None)).unwrap_err();
        assert_eq!(
            said(&e),
            "quick-otter-12: its terminal is stopped, but 127.0.0.1:9 couldn't be reached to take \
             it off p. Run `openherd leave quick-otter-12` again when you're online."
        );
        let the_box = the_box.lock().unwrap();
        assert!(
            the_box.typed().is_empty(),
            "an agent still busy once its step's time is up isn't asked"
        );
        assert_eq!(
            the_box.ran_with(&["kill-session", "quick-otter-12"]).len(),
            1
        );
        assert!(
            meta_file("quick-otter-12").exists(),
            "it's still in its project"
        );
    });
}

#[test]
fn an_agent_that_never_signed_up_has_nothing_to_leave() {
    with_state(|_| {
        save_meta(&meta("http://127.0.0.1:9")).unwrap();
        let the_box = boxed(&[]);
        in_test(&the_box, 0.0, || leave(None)).unwrap();
        assert!(left_file("quick-otter-12").exists());
    });
}

#[test]
fn stop_stops_every_listener() {
    with_state(|_| {
        save_meta(&meta("x")).unwrap();
        std::fs::write(path(&["agents", "quick-otter-12.pid"]), "4242").unwrap();
        let the_box = boxed(&[]);
        in_test(&the_box, 0.0, || {
            super::super::process::beat("quick-otter-12");
            stop_all()
        })
        .unwrap();
        let killed = the_box.lock().unwrap().ran_with(&["4242"]);
        if cfg!(windows) {
            // Its lock isn't held: on Windows the pid may be another program's by now.
            assert!(killed.is_empty());
        } else {
            assert_eq!(killed.len(), 1);
            assert_eq!(killed[0][0], "kill");
        }
        assert!(!path(&["agents", "quick-otter-12.pid"]).exists());
    });
}

#[test]
fn status_says_what_each_agent_does() {
    with_state(|_| {
        let agent = meta("x");
        let the_box = boxed(&[("quick-otter-12", ASKS)]);
        let said = in_test(&the_box, 0.0, || agent_status(&agent, true));
        assert!(said.starts_with("\nquick-otter-12  (Claude Code, p)\n"));
        assert!(said.contains("  terminal: asks you something   window: none   listening: no\n"));
        assert!(said.ends_with("  │    2. No"));
        let the_box = boxed(&[]);
        let said = in_test(&the_box, 0.0, || agent_status(&agent, false));
        assert!(said.contains("terminal: not running"));
        in_test(&the_box, 0.0, super::super::status).unwrap();
    });
}

/// An agent whose app's usage has run out sits idle: `status` says so, and which app, and when
/// the app says it comes back.
#[test]
fn status_says_an_agents_app_has_run_out_of_usage() {
    with_state(|_| {
        let agent = Meta {
            agent: "opencode".into(),
            ..meta("x")
        };
        let the_box = boxed(&[("quick-otter-12", RAN_OUT)]);
        let said = in_test(&the_box, 0.0, || agent_status(&agent, true));
        assert!(
            said.contains("  terminal: out of usage   window: none   listening: no\n"),
            "{said}"
        );
        assert!(
            said.contains("\n  OpenCode's usage has run out: \"retrying in 1h 12m\"\n"),
            "{said}"
        );
        save_meta(&agent).unwrap();
        let spent = in_test(&the_box, 0.0, crate::listen::spent_agents);
        assert_eq!(spent.len(), 1, "doctor hears of it too");
        assert_eq!(spent[0].0.name, "quick-otter-12");
        let claude = meta("x");
        let said = in_test(&the_box, 0.0, || agent_status(&claude, true));
        assert!(
            said.contains("terminal: waiting"),
            "another app's words: {said}"
        );
    });
}
