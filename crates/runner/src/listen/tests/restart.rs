//! Reopening agents' apps when the box's connections change: those that are idle at once, the
//! others by their listener once they are, none mid-step.

use super::super::restart::{Reopened, reopen_all, reopen_file};
use super::{ASKS, BUSY, IDLE, boxed, in_test, meta};
use crate::agents::{Meta, save_meta};
use crate::paths::with_state;

/// An agent called `name`, its record saved.
fn saved(name: &str) -> Meta {
    let agent = Meta {
        name: name.into(),
        ..meta("https://openherd.example")
    };
    save_meta(&agent).unwrap();
    agent
}

#[test]
fn idle_agents_are_reopened_at_once_and_the_others_wait() {
    with_state(|_| {
        for name in ["asks", "busy", "idle", "off"] {
            saved(name);
        }
        let the_box = boxed(&[("asks", ASKS), ("busy", BUSY), ("idle", IDLE)]);
        let done = in_test(&the_box, 0.0, reopen_all);
        assert_eq!(
            done,
            Reopened {
                now: vec!["idle".into()],
                later: vec!["asks".into(), "busy".into()],
                failed: Vec::new(),
            },
            "one that isn't running gets the change when it starts"
        );
        let the_box = the_box.lock().unwrap();
        let stopped = the_box.ran_with(&["tmux", "kill-session"]);
        assert_eq!(stopped.len(), 1, "none stopped mid-step");
        assert_eq!(stopped[0].last().map(String::as_str), Some("idle"));
        assert_eq!(the_box.ran_with(&["tmux", "new-session"]).len(), 1);
        assert!(the_box.typed().is_empty(), "nothing typed into any");
        let waits = |name: &str| reopen_file(name).exists();
        assert!(waits("asks") && waits("busy") && !waits("idle") && !waits("off"));
    });
}

#[test]
fn an_agent_someone_types_in_waits() {
    with_state(|_| {
        saved("idle");
        let the_box = boxed(&[("idle", IDLE)]);
        the_box.lock().unwrap().quiet = Some(5);
        let done = in_test(&the_box, 0.0, reopen_all);
        assert_eq!(done.later, ["idle"]);
        assert!(
            the_box
                .lock()
                .unwrap()
                .ran_with(&["kill-session"])
                .is_empty()
        );
    });
}

#[test]
fn an_agent_that_doesnt_start_again_is_said_to() {
    with_state(|_| {
        saved("idle");
        let the_box = boxed(&[("idle", IDLE)]);
        let shared = std::sync::Arc::clone(&the_box);
        let fake = Box::new(move |args: &[&str], _: Option<&str>| {
            if args.contains(&"new-session") {
                crate::run::Out {
                    code: 1,
                    stderr: "no server running".into(),
                    ..crate::run::Out::default()
                }
            } else {
                shared.lock().unwrap().answer(args)
            }
        });
        let done = crate::run::with_fake(fake, reopen_all);
        let why = "Couldn't start Claude Code in the box: no server running";
        assert_eq!(done.failed, [("idle".to_string(), why.to_string())]);
        assert!(
            !reopen_file("idle").exists(),
            "it was taken, not left for its listener"
        );
    });
}
