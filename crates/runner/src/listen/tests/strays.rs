//! Agents whose listener stopped, the marks of agents being started or leaving, and the last agent
//! out.

use super::super::clock::{self, Fake};
use super::super::mark::{any_marked, mark};
use super::super::process::{beat, hold};
use super::super::strays::{any_agent_here, last_out, unheard};
use super::{IDLE, Shared, boxed, in_test};
use crate::agents::{Meta, save_meta};
use crate::paths::{path, with_state};

/// Saves the record of an agent called `name`.
fn agent(name: &str) {
    save_meta(&Meta {
        name: name.into(),
        project: "p".into(),
        ..Meta::default()
    })
    .unwrap();
}

/// Says that a listener runs for the agent, as one does.
fn listens(name: &str) {
    std::fs::write(path(&["agents", &format!("{name}.pid")]), "7").unwrap();
    beat(name);
}

#[test]
fn only_a_running_terminal_with_no_listener_needs_one() {
    with_state(|_| {
        for name in ["busy-0", "leaving-1", "listens-2", "runs-3", "stopped-4"] {
            agent(name);
        }
        let run = ["busy-0", "leaving-1", "listens-2", "runs-3"];
        let the_box = boxed(&run.map(|name| (name, IDLE)));
        let busy = in_test(&the_box, 900.0, || hold("busy-0").unwrap());
        assert!(busy.is_some(), "its last heartbeat is 100 seconds old");
        in_test(&the_box, 1000.0, || {
            listens("listens-2");
            let leaving = mark("leaving-1");
            assert_eq!(unheard(), ["runs-3"]);
            drop(leaving);
            assert_eq!(unheard(), ["leaving-1", "runs-3"]);
        });
    });
}

#[test]
fn a_mark_lasts_as_long_as_its_program() {
    with_state(|_| {
        assert!(!any_marked());
        let first = mark("new-one");
        assert!(any_marked());
        drop(mark("new-one"));
        assert!(any_marked(), "a second start of it takes no mark away");
        drop(first);
        assert!(!any_marked());
        // As a program leaves it whose window was closed while it set the agent up.
        std::fs::write(path(&["agents", "new-one.mark"]), "").unwrap();
        assert!(!any_marked(), "one no program holds says nothing");
    });
}

/// Whether the box was taken down.
fn down(the_box: &Shared) -> bool {
    !the_box
        .lock()
        .unwrap()
        .ran_with(&["rm", "openherd-box"])
        .is_empty()
}

#[test]
fn the_last_agent_out_stops_the_box() {
    with_state(|_| {
        agent("quick-otter-12");
        let running = boxed(&[("quick-otter-12", IDLE)]);
        in_test(&running, 1000.0, last_out);
        assert!(!down(&running), "an agent's terminal runs in it");
        let the_box = boxed(&[]);
        in_test(&the_box, 1000.0, || {
            listens("quick-otter-12");
            assert!(any_agent_here(), "its listener starts its terminal again");
            last_out();
            // A minute on, that listener has ended.
            clock::on(Fake::at(1060.0), || {
                let starting = mark("new-one");
                last_out();
                assert!(!down(&the_box), "an agent is being started");
                drop(starting);
                last_out();
            });
        });
        assert!(down(&the_box));
    });
}
