//! The listening loop, with a fake box and a fake OpenHerd: what it types, and when; and reading
//! the agent's terminal. The Python checks test these parts one by one; these run the loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::super::goodbye::{LAST_WORD, LEAVE};
use super::super::hearing::{Heard, Note};
use super::super::listening::{Ears, Listener};
use super::super::parting::leave_file;
use super::super::process::listener_pid;
use super::super::terminal::{NEVER, asking, look, tail, working};
use super::stub::{Stub, ok};
use super::{ASKS, BUSY, IDLE, RAN_OUT, Shared, boxed, in_test, meta};
use crate::agents::{Meta, left_file, meta_file, save_meta};
use crate::paths::{path, with_state};

/// Runs a listener for `agent` until the box has been looked at `looks` times (or it stops on
/// its own), with `heard` raised as the test says: its notes.
pub(super) fn listen_until(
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
        listener.take_up();
        listener.run();
        listener.tidy();
    });
    notes.lock().unwrap().clone()
}

/// Messages wait, some for the agent itself.
pub(super) fn direct(heard: &Arc<Heard>) {
    heard.new.set();
    heard.direct.set();
}

pub(super) const TOLD: &str = "[OpenHerd runner] 2 new messages on OpenHerd (1 for you directly). Read them \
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
        for (app, screen, hears) in [
            ("claude", BUSY, true),
            ("copilot", " ◎ Working · 578 B ctrl+c interrupt\n", true),
            ("opencode", "   ⬝■■■■■■⬝  esc interrupt\n", true),
            ("opencode", RAN_OUT, false),
            ("grok", "Thinking… [stop]\n", false),
        ] {
            let agent = Meta {
                agent: app.into(),
                ..meta(&stub.site)
            };
            stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
            let the_box = boxed(&[("quick-otter-12", screen)]);
            let notes = listen_until(&the_box, &agent, 3, direct);
            let typed = the_box.lock().unwrap().typed();
            assert_eq!(typed, vec![TOLD; usize::from(hears)], "{app}: {screen}");
            let said_busy = notes
                .iter()
                .any(|n| n.contains("quick-otter-12's busy terminal"));
            assert_eq!(said_busy, hears);
        }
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
            .filter(|n| n.contains("only in threads followed by quick-otter-12"))
            .collect();
        assert_eq!(held.len(), 1, "the log says when, once");
    });
}

#[test]
fn messages_for_the_agent_itself_are_a_line_a_minute() {
    with_state(|_| {
        let stub = Stub::start();
        let one = |last| ok(json!({"count": 1, "direct": 1, "last": last}));
        stub.answer(vec![one(9), one(11), one(11)]);
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 100, |heard| {
            direct(heard);
            let more = Arc::clone(heard);
            the_box
                .lock()
                .unwrap()
                .raise
                .push((3, Box::new(move || direct(&more))));
        });
        let at = the_box.lock().unwrap().typed_at();
        assert_eq!(at.len(), 2);
        assert!((60.0..65.0).contains(&(at[1] - at[0])), "{at:?}");
        let held: Vec<_> = notes.iter().filter(|n| n.contains("telling it")).collect();
        assert_eq!(held.len(), 1);
        assert!(
            held[0].contains("new messages for quick-otter-12;"),
            "{held:?}"
        );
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

/// An agent asked to leave hears it's leaving, and is taken off its project as soon as it has
/// answered: it needn't leave itself.
#[test]
fn an_agent_asked_to_leave_hears_so_then_is_taken_off() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({}))]);
        let agent = meta(&stub.site);
        ask(&agent);
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &agent, 1000, |_| {});
        let the_box = the_box.lock().unwrap();
        assert_eq!(the_box.typed(), [LEAVE], "{notes:?}");
        assert!(
            stub.paths()
                .contains(&"POST /v1/projects/p/leave".to_string())
        );
        assert!(left_file(&agent.name).exists() && !meta_file(&agent.name).exists());
        assert!(!leave_file(&agent.name).exists());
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
    });
}

/// Asks the agent to leave, as `ask_to_leave` does before it sees to the listener.
fn ask(agent: &Meta) {
    let file = leave_file(&agent.name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, "").unwrap();
}

/// An agent that can't answer (its app has run out of usage, or its terminal stopped) is taken off
/// at once, untold.
#[test]
fn an_agent_that_cant_answer_is_taken_off_at_once() {
    for (screens, why) in [
        (
            vec![("quick-otter-12", RAN_OUT)],
            "OpenCode's usage has run out",
        ),
        (vec![], "its terminal isn't running"),
    ] {
        with_state(|_| {
            let stub = Stub::start();
            stub.answer(vec![ok(json!({}))]);
            let agent = Meta {
                agent: "opencode".into(),
                ..meta(&stub.site)
            };
            ask(&agent);
            let the_box = boxed(&screens);
            let notes = listen_until(&the_box, &agent, 1000, |_| {});
            let cant = format!("quick-otter-12 can't answer ({why}");
            assert!(notes.iter().any(|n| n.starts_with(&cant)), "{notes:?}");
            assert!(the_box.lock().unwrap().typed().is_empty());
            assert!(left_file(&agent.name).exists());
        });
    }
}

/// Opening an agent again while it finishes its step keeps it in its project, with the listener
/// it has: its heartbeat stays fresh, however long that step takes.
#[test]
fn an_agent_opened_again_before_it_left_stays() {
    with_state(|_| {
        let stub = Stub::start();
        let agent = meta(&stub.site);
        ask(&agent);
        let the_box = boxed(&[("quick-otter-12", BUSY)]);
        let listens = Arc::new(AtomicBool::new(false));
        let asked = leave_file(&agent.name);
        std::fs::write(path(&["agents", "quick-otter-12.pid"]), "7").unwrap();
        let seen = Arc::clone(&listens);
        let open = move || {
            seen.store(listener_pid("quick-otter-12").is_some(), Ordering::Relaxed);
            std::fs::remove_file(&asked).unwrap();
        };
        the_box.lock().unwrap().raise.push((13, Box::new(open)));
        let notes = listen_until(&the_box, &agent, 100, |_| {});
        assert!(
            notes.contains(&"quick-otter-12 was opened again; it stays".to_string()),
            "{notes:?}"
        );
        assert!(listens.load(Ordering::Relaxed), "24 seconds on");
        assert!(the_box.lock().unwrap().typed().is_empty());
        assert!(meta_file(&agent.name).exists());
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
        ("  ↑/↓ Navigate · enter Confirm", "Navigate · enter Confirm"), // Antigravity's first run
    ] {
        assert_eq!(asking(screen).as_deref(), Some(question));
    }
    assert_eq!(tail(Some("a  \n\n b\n c\n\n"), 2), [" b", " c"]);
    assert!(tail(None, 6).is_empty());
}
