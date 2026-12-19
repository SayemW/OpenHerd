//! The agent's window: an agent opened in a terminal works while that window is open, and leaves
//! once it has been closed a while. The window says it's open every few seconds; the listener
//! watches. Python: `listener_check.py`, from "an agent started with no terminal has no window"
//! to "the last agent out stops the box"; `windows_check.py`, "a window says it shows the agent,
//! again and again".

use std::time::{Duration, Instant};

use super::super::clock::{self, Fake};
use super::super::strays::{any_agent_here, any_starting, last_out, stray_words, strays};
use super::super::window::{
    Watch, claim, claim_window, moved, starting, window, window_beat, window_file, window_open,
};
use super::{boxed, in_test, meta};
use crate::agents::{Meta, meta_file, save_meta};
use crate::paths::with_state;

/// The listener looking every 5 seconds for `seconds`, the window beating meanwhile if
/// `beating`: whether it found the window closed.
fn look_for(clock: &Fake, watch: &mut Watch, seconds: u32, beating: bool) -> bool {
    let mut closed = false;
    for _ in 0..seconds / 5 {
        clock.advance(5.0);
        if beating {
            claim(&window_file("windowed-one"), 200.0);
        }
        closed = watch.closed() || closed;
    }
    closed
}

#[test]
fn a_window_keeps_its_agent_until_it_has_been_closed_a_while() {
    with_state(|_| {
        let clock = Fake::at(1000.0);
        clock::on(clock.clone(), || {
            let (win, file) = ("windowed-one", window_file("windowed-one"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            assert!(
                window(win).is_none() && !window_open(win),
                "an agent started with no terminal has no window"
            );
            assert!(
                claim(&file, 100.0) && window_open(win),
                "a window says it shows the agent"
            );
            assert!(
                claim(&file, 200.0) && !claim(&file, 100.0),
                "a window opened later takes the agent over, and the first one stops saying it's open"
            );
            let since =
                window(win).and_then(|w| w.get("since").and_then(serde_json::Value::as_f64));
            assert_eq!(
                since,
                Some(200.0),
                "the agent's window is then the newer one"
            );
            let mut watch = Watch::new(win);
            assert!(
                !look_for(&clock, &mut watch, 300, true),
                "an open window keeps its agent"
            );
            assert!(
                !look_for(&clock, &mut watch, 25, false),
                "a closed window: the agent stays a while, in case it was a slip"
            );
            assert!(
                look_for(&clock, &mut watch, 30, false),
                "and leaves once no window has shown it for that long"
            );
            let mut watch = Watch::new(win);
            clock.advance(3600.0);
            assert!(
                !watch.closed(),
                "the time this computer slept doesn't count: its windows slept too"
            );
        });
    });
}

#[test]
fn a_window_reads_its_own_time_back_as_it_wrote_it() {
    with_state(|_| {
        let file = window_file("quick-otter-12");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        for i in 0..5000_u32 {
            let since = 1_797_545_418.0 + f64::from(i) * 0.000_123_457;
            assert!(claim(&file, since) && claim(&file, since), "{since}");
        }
    });
}

#[test]
fn a_window_says_it_shows_the_agent_again_and_again() {
    with_state(|_| {
        let (name, file) = ("quick-otter-12", window_file("quick-otter-12"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let since = crate::paths::now();
        assert!(claim(&file, since), "it takes the agent");
        assert!(claim(&file, since), "and says so again");
        assert!(window_open(name), "{:?}", std::fs::read_to_string(&file));
        let text = std::fs::read_to_string(&file).unwrap();
        let w: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            w["pid"],
            std::process::id(),
            "it names this runner, as Python did"
        );
    });
}

#[test]
fn this_window_beats_until_dropped_and_knows_when_another_took_the_agent() {
    with_state(|_| {
        clock::on(Fake::at(5000.0), || {
            let shown = claim_window("quick-otter-12").unwrap();
            assert!(window_open("quick-otter-12") && !moved("quick-otter-12", shown.since));
            assert!((shown.since - 5000.0).abs() < f64::EPSILON);
            claim(&window_file("quick-otter-12"), 5001.0);
            assert!(
                moved("quick-otter-12", shown.since),
                "a window opened later took it"
            );
            claim(&window_file("quick-otter-12"), 4999.0);
            assert!(
                !moved("quick-otter-12", 5001.0),
                "one opened earlier writing as it's taken over takes nothing"
            );
            let began = Instant::now();
            drop(shown);
            assert!(
                began.elapsed() < Duration::from_secs(2),
                "it stops beating at once"
            );
            let gone = claim_window("gone-one").unwrap();
            std::fs::remove_file(window_file("gone-one")).unwrap();
            assert!(
                !moved("gone-one", gone.since),
                "an agent that left has no window to move to"
            );
        });
    });
}

/// A window beats while its agent has a record; once the agent has left, and leaving removed the
/// window's file, it writes none again.
#[test]
fn a_window_says_nothing_once_its_agent_has_left() {
    with_state(|_| {
        let agent = Meta {
            name: "gone-one".into(),
            project: "p".into(),
            ..Meta::default()
        };
        save_meta(&agent).unwrap();
        let (file, record) = (window_file("gone-one"), meta_file("gone-one"));
        assert!(window_beat(&file, &record, 1.0) && file.exists());
        std::fs::remove_file(&record).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(
            window_beat(&file, &record, 1.0),
            "it beats on, until its window ends"
        );
        assert!(!file.exists(), "and writes nothing");
    });
}

/// Three agents: one whose window closed, one whose window is open, one with no window.
fn three_agents(clock: &Fake) {
    for name in ["stray-one", "open-one", "headless-one"] {
        let agent = Meta {
            name: name.into(),
            project: "p".into(),
            ..Meta::default()
        };
        save_meta(&agent).unwrap();
    }
    claim(&window_file("stray-one"), 1.0);
    clock.advance(60.0);
    claim(&window_file("open-one"), 2.0);
}

#[test]
fn an_agent_whose_window_closed_unseen_is_found_next_time() {
    with_state(|_| {
        let the_box = boxed(&[("stray-one", "a screen")]);
        in_test(&the_box, 1000.0, || {
            let clock = Fake::at(1000.0);
            clock::on(clock.clone(), || {
                three_agents(&clock);
                let found: Vec<String> = strays().into_iter().map(|m| m.name).collect();
                assert_eq!(
                    found,
                    ["stray-one"],
                    "an agent whose window closed with no listener to see it is found on the \
                     next run"
                );
                std::fs::write(crate::paths::path(&["agents", "stray-one.pid"]), "7").unwrap();
                super::super::process::beat("stray-one");
                assert!(strays().is_empty(), "not while its listener runs");
            });
        });
        assert_eq!(
            stray_words(&meta("x")),
            "quick-otter-12 stopped when its window closed while nothing could see it (this \
             computer turned off, say). It shows as offline in p.\n  Go on with it, in a window \
             of its own: openherd open quick-otter-12\n  Take it off the project:            \
             openherd leave quick-otter-12\n"
        );
    });
}

#[test]
fn a_terminal_a_stray_left_running_is_stopped() {
    with_state(|_| {
        let the_box = boxed(&[("stray-one", "a screen")]);
        let clock = Fake::at(1000.0);
        in_test(&the_box, 1000.0, || {
            clock::on(clock.clone(), || {
                three_agents(&clock);
                strays();
            });
        });
        let killed = the_box
            .lock()
            .unwrap()
            .ran_with(&["kill-session", "stray-one"]);
        assert!(
            !killed.is_empty(),
            "and a terminal it left running is stopped"
        );
    });
}

#[test]
fn the_box_stays_up_while_an_agent_needs_it() {
    with_state(|_| {
        let the_box = boxed(&[]);
        in_test(&the_box, 1000.0, || {
            let clock = Fake::at(crate::paths::now());
            clock::on(clock.clone(), || {
                three_agents(&clock);
                claim(&window_file("open-one"), 3.0);
                assert!(
                    any_agent_here(),
                    "the box stays up while any agent's window is open"
                );
                std::fs::remove_file(window_file("open-one")).unwrap();
                assert!(!any_agent_here() && !any_starting());
                let mark = starting("new-one");
                assert!(any_starting(), "and while an agent is being started");
                let again = starting("new-one");
                drop(again);
                assert!(any_starting(), "a second start of it takes no mark away");
                drop(mark);
                assert!(
                    !any_starting(),
                    "with its mark gone, nothing keeps the box up"
                );
                // As a program leaves it whose window was closed while it set the agent up.
                std::fs::write(crate::paths::path(&["agents", "new-one.starting"]), "").unwrap();
                assert!(!any_starting(), "nor does one no program holds");
                last_out();
            });
        });
        let the_box = boxed(&[("headless-one", "a screen")]);
        in_test(&the_box, 1000.0, || {
            assert!(
                any_agent_here(),
                "an agent whose terminal runs needs the box"
            );
        });
    });
}

#[test]
fn the_last_agent_out_stops_the_box() {
    with_state(|_| {
        let the_box = boxed(&[]);
        in_test(&the_box, 1000.0, || {
            let mark = starting("new-one");
            last_out();
            drop(mark);
        });
        assert!(
            the_box
                .lock()
                .unwrap()
                .ran_with(&["rm", "openherd-box"])
                .is_empty()
        );
        in_test(&the_box, 1000.0, last_out);
        let downs = the_box.lock().unwrap().ran_with(&["rm", "openherd-box"]);
        assert!(!downs.is_empty(), "the last agent out stops the box");
    });
}
