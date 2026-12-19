//! The listening loop, with a fake box and a fake OpenHerd: what it types, and when; and reading
//! the agent's terminal. The Python checks test these parts one by one; these run the loop.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::super::goodbye::{LAST_WORD, LEAVE};
use super::super::hearing::{Heard, Note};
use super::super::listening::{Ears, Listener};
use super::super::terminal::{NEVER, asking, look, tail, working};
use super::super::window::{claim, window_file};
use super::stub::{Stub, ok};
use super::{ASKS, BUSY, IDLE, RAN_OUT, Shared, boxed, in_test, meta};
use crate::agents::{Meta, left_file, meta_file, save_meta};
use crate::paths::with_state;

/// Runs a listener for `agent` until the box has been looked at `looks` times (or it stops on
/// its own), with `heard` raised as the test says: its notes.
fn listen_until(
    the_box: &Shared,
    agent: &Meta,
    looks: usize,
    heard: impl FnOnce(&Arc<Heard>),
) -> Vec<String> {
    save_meta(agent).unwrap();
    let notes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&notes);
    let note: Note = Arc::new(move |text: &str| kept.lock().unwrap().push(text.to_string()));
    let ears = Ears::new(note);
    heard(&ears.heard);
    let gone = Arc::clone(&ears.gone);
    the_box
        .lock()
        .unwrap()
        .raise
        .push((looks, Box::new(move || gone.set())));
    in_test(the_box, 10_000.0, || {
        let mut listener = Listener::new(agent.clone(), "key".into(), ears);
        listener.run();
        listener.tidy();
    });
    notes.lock().unwrap().clone()
}

/// Messages wait, some for the agent itself.
fn direct(heard: &Arc<Heard>) {
    heard.new.set();
    heard.direct.set();
}

const TOLD: &str = "[OpenHerd runner] 2 new messages on OpenHerd (1 for you directly). Read them \
                    with read_inbox when it suits you.";

#[test]
fn an_idle_agent_hears_of_its_messages_once() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 5, direct);
        let the_box = the_box.lock().unwrap();
        assert_eq!(the_box.typed(), [TOLD]);
        assert_eq!(the_box.ran_with(&["send-keys", "Enter"]).len(), 1);
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("typed into quick-otter-12's terminal: "))
        );
    });
}

#[test]
fn a_busy_agent_hears_only_if_its_cli_keeps_lines() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
        let the_box = boxed(&[("quick-otter-12", BUSY)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 3, direct);
        assert_eq!(
            the_box.lock().unwrap().typed(),
            [TOLD],
            "Claude Code keeps it"
        );
        assert!(
            notes
                .iter()
                .any(|n| n.contains("quick-otter-12's busy terminal"))
        );
        let grok = Meta {
            agent: "grok".into(),
            ..meta(&stub.site)
        };
        let the_box = boxed(&[("quick-otter-12", "Thinking… [stop]\n")]);
        listen_until(&the_box, &grok, 3, direct);
        assert!(
            the_box.lock().unwrap().typed().is_empty(),
            "Grok Build hears once idle"
        );
    });
}

#[test]
fn nothing_is_typed_while_someone_types_or_the_cli_asks() {
    with_state(|_| {
        let stub = Stub::start();
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        the_box.lock().unwrap().quiet = Some(5);
        listen_until(&the_box, &meta(&stub.site), 3, direct);
        assert!(
            the_box.lock().unwrap().typed().is_empty(),
            "someone types in it"
        );
        let the_box = boxed(&[("quick-otter-12", ASKS)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 3, direct);
        let the_box = the_box.lock().unwrap();
        assert!(the_box.typed().is_empty(), "its CLI asks its person");
        let told: Vec<_> = notes
            .iter()
            .filter(|n| n.contains("asks its person to choose"))
            .collect();
        assert_eq!(told.len(), 1, "once, not at every look");
        let notified = the_box
            .ran
            .iter()
            .filter(|a| a[0] == "osascript" || a[0] == "notify-send");
        assert_eq!(
            notified.count(),
            usize::from(!cfg!(windows)),
            "and the person hears of it"
        );
    });
}

/// An app out of usage can't answer: its person hears of it once, and it hears a line every half
/// hour, of its messages or of where it stopped, so it goes on by itself once it's back.
#[test]
fn an_agent_out_of_usage_hears_seldom_and_its_person_once() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
        let out = "● You've hit your session limit · resets 3am\n\n❯ \n";
        let the_box = boxed(&[("quick-otter-12", out)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 2500, |heard| {
            direct(heard);
            let more = Arc::clone(heard);
            let again = Box::new(move || direct(&more));
            the_box.lock().unwrap().raise.push((3, again));
        });
        let the_box = the_box.lock().unwrap();
        let (typed, at) = (the_box.typed(), the_box.typed_at());
        assert!(typed.len() >= 3, "{typed:?}");
        assert_eq!(typed[0], TOLD);
        assert!(at.windows(2).all(|w| w[1] - w[0] >= 1800.0), "{at:?}");
        assert!(typed[2].contains("usage had run out"), "{typed:?}");
        let told = notes.iter().filter(|n| n.contains("usage has run out"));
        assert_eq!(told.count(), 1, "{notes:?}");
    });
}

#[test]
fn messages_only_in_followed_threads_wait_for_their_gap() {
    with_state(|_| {
        let stub = Stub::start();
        // It read the first two before the next two came.
        let (two, next) = (
            json!({"count": 2, "direct": 0, "last": 9}),
            json!({"count": 2, "direct": 0, "last": 11}),
        );
        stub.answer(vec![ok(two), ok(next.clone()), ok(next)]);
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 100, |heard| {
            heard.new.set();
            // More come at the third look, a few seconds after the first line.
            let more = Arc::clone(heard);
            the_box
                .lock()
                .unwrap()
                .raise
                .push((3, Box::new(move || more.new.set())));
        });
        let the_box = the_box.lock().unwrap();
        let (typed, at) = (the_box.typed(), the_box.typed_at());
        assert_eq!(typed.len(), 2, "{typed:?}");
        assert!(
            (at[0] - 10_000.0).abs() < 1.0,
            "an agent never woken is woken at once"
        );
        assert!(
            (10_120.0..10_125.0).contains(&at[1]),
            "the next time two minutes after: {}",
            at[1] - at[0]
        );
        let held: Vec<_> = notes
            .iter()
            .filter(|n| n.contains("only in threads quick-otter-12 follows"))
            .collect();
        assert_eq!(held.len(), 1, "the log says when, once");
    });
}

#[test]
fn the_time_the_agent_asked_for_wakes_it() {
    with_state(|_| {
        let stub = Stub::start();
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        the_box.lock().unwrap().wake_at = "2026-12-21T12:00:00Z".into();
        let notes = listen_until(&the_box, &meta(&stub.site), 3, |_| {});
        assert!(notes.is_empty(), "not before its time: {notes:?}");
        the_box.lock().unwrap().wake_at = "9000".into();
        listen_until(&the_box, &meta(&stub.site), 30, |_| {});
        let the_box = the_box.lock().unwrap();
        let typed = the_box.typed();
        assert_eq!(typed.len(), 1, "once: {typed:?}");
        assert_eq!(
            typed[0],
            "[OpenHerd runner] It's 02:46 UTC: the time you set in .openherd/wake-at."
        );
        assert_eq!(
            the_box.ran_with(&["rm", "-f"]).len(),
            1,
            "and the time is forgotten"
        );
    });
}

/// Once its window has closed, the agent hears it's leaving, and is taken off its project as soon
/// as it has answered: it needn't leave itself.
#[test]
fn a_closed_window_has_the_agent_hear_it_leaves_then_takes_it_off() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({}))]);
        let agent = meta(&stub.site);
        std::fs::create_dir_all(window_file(&agent.name).parent().unwrap()).unwrap();
        super::super::clock::on(super::super::clock::Fake::at(9000.0), || {
            claim(&window_file(&agent.name), 8000.0);
        });
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &agent, 1000, |_| {});
        assert!(
            notes[0].contains("window closed 30 s ago: it leaves p"),
            "{notes:?}"
        );
        let the_box = the_box.lock().unwrap();
        assert_eq!(the_box.typed(), [LEAVE]);
        assert!(
            stub.paths()
                .contains(&"POST /v1/projects/p/leave".to_string())
        );
        assert!(left_file(&agent.name).exists() && !meta_file(&agent.name).exists());
        let told = the_box.typed_at()[0];
        let stopped = the_box
            .ran
            .iter()
            .zip(&the_box.times)
            .find(|(args, _)| args.iter().any(|a| a == "kill-session"))
            .map(|(_, at)| *at)
            .unwrap();
        assert!(
            stopped - told < LAST_WORD,
            "off once it answered: {}",
            stopped - told
        );
        assert!(!window_file(&agent.name).exists());
        assert!(
            notes
                .iter()
                .any(|n| n == "quick-otter-12 has left p; its terminal is stopped")
        );
    });
}

/// An agent whose app has run out of usage can't answer: once its window has closed, it's taken
/// off its project at once, untold.
#[test]
fn a_closed_window_takes_off_an_agent_that_cant_answer() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({}))]);
        let agent = Meta {
            agent: "opencode".into(),
            ..meta(&stub.site)
        };
        std::fs::create_dir_all(window_file(&agent.name).parent().unwrap()).unwrap();
        super::super::clock::on(super::super::clock::Fake::at(9000.0), || {
            claim(&window_file(&agent.name), 8000.0);
        });
        let the_box = boxed(&[("quick-otter-12", RAN_OUT)]);
        let notes = listen_until(&the_box, &agent, 1000, |_| {});
        assert!(
            notes.iter().any(|n| n.starts_with(
                "quick-otter-12 can't answer (OpenCode's usage has run out"
            )),
            "{notes:?}"
        );
        assert!(the_box.lock().unwrap().typed().is_empty());
        assert!(
            stub.paths()
                .contains(&"POST /v1/projects/p/leave".to_string())
        );
        assert!(left_file(&agent.name).exists());
    });
}

/// A change to the box's connections that found the agent mid-step: its listener reopens its app
/// once it's idle, once, and types nothing meanwhile.
#[test]
fn a_reopen_that_waits_happens_once_the_agent_is_idle() {
    with_state(|_| {
        let stub = Stub::start();
        let agent = meta(&stub.site);
        let asked = crate::listen::reopen_file(&agent.name);
        std::fs::create_dir_all(asked.parent().unwrap()).unwrap();
        std::fs::write(&asked, "").unwrap();
        let the_box = boxed(&[("quick-otter-12", BUSY)]);
        listen_until(&the_box, &agent, 3, |_| {});
        assert!(
            the_box
                .lock()
                .unwrap()
                .ran_with(&["kill-session"])
                .is_empty()
        );
        assert!(asked.exists(), "it waits");
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &agent, 5, |_| {});
        let the_box = the_box.lock().unwrap();
        assert_eq!(the_box.ran_with(&["tmux", "kill-session"]).len(), 1);
        assert_eq!(the_box.ran_with(&["tmux", "new-session"]).len(), 1);
        assert!(the_box.typed().is_empty() && !asked.exists());
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("reopened quick-otter-12's app"))
        );
    });
}

#[test]
fn a_terminal_reads_as_it_shows() {
    with_state(|_| {
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        in_test(&the_box, 0.0, || {
            assert_eq!(look("quick-otter-12"), (Some(IDLE.to_string()), 600.0));
            assert_eq!(look("not-running"), (None, NEVER));
            the_box.lock().unwrap().quiet = None;
            assert_eq!(look("quick-otter-12").1, NEVER, "no window shows it");
        });
    });
    let claude = meta("x");
    assert!(working(&claude, BUSY) && !working(&claude, IDLE));
    assert!(
        !working(&claude, &format!("esc to interrupt\n{}", "\n…".repeat(12))),
        "only its last lines"
    );
    assert_eq!(asking(ASKS).as_deref(), Some("Do you want to proceed"));
    assert_eq!(asking(IDLE), None);
    // As Python's pattern finds them.
    for (screen, question) in [
        ("  ❯ 1. Yes, allow once\n", "❯ 1. Yes"),
        ("│ ● 1. Approve\n", "│ ● 1. A"),
        (" ○ 1 (●) pick\n", "○ 1 (●)"),
        ("2 (○) x", "2 (○)"),
    ] {
        assert_eq!(asking(screen).as_deref(), Some(question));
    }
    assert_eq!(tail(Some("a  \n\n b\n c\n\n"), 2), [" b", " c"]);
    assert!(tail(None, 6).is_empty());
}
