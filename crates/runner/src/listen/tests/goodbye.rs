//! A leaving agent's goodbye: it answers when it can, and leaving waits for nothing when it
//! can't.

use serde_json::json;

use super::super::clock;
use super::super::goodbye::{FINISH_STEP, STILL, ready};
use super::super::leave;
use super::commands::with_key;
use super::stub::{Stub, ok};
use super::{ASKS, BUSY, IDLE, RAN_OUT, boxed, in_test, meta};
use crate::agents::{Meta, left_file, save_meta};
use crate::paths::with_state;

#[test]
fn an_agent_answers_once_its_terminal_runs_idle_and_asks_nothing() {
    let claude = meta("x");
    let opencode = Meta {
        agent: "opencode".into(),
        ..meta("x")
    };
    for (agent, screens, said) in [
        (&claude, vec![("quick-otter-12", IDLE)], None),
        (&claude, vec![], Some("its terminal isn't running")),
        (
            &claude,
            vec![("quick-otter-12", ASKS)],
            Some("its terminal asks you something"),
        ),
        (
            &opencode,
            vec![("quick-otter-12", RAN_OUT)],
            Some("OpenCode's usage has run out: \"retrying in 1h 12m\""),
        ),
    ] {
        let the_box = boxed(&screens);
        let (got, took) = in_test(&the_box, 0.0, || {
            (ready(agent, FINISH_STEP, &|| {}).err(), clock::now())
        });
        assert_eq!(got.as_deref(), said, "{screens:?}");
        assert!(took < 1.0, "it's so at once: {screens:?}");
    }
}

#[test]
fn a_working_agent_has_its_time_unless_its_terminal_stands_still() {
    let agent = meta("x");
    let the_box = boxed(&[("quick-otter-12", BUSY)]);
    let (got, took) = in_test(&the_box, 0.0, || {
        (ready(&agent, 10.0, &|| {}), clock::now())
    });
    assert_eq!(got, Err("it's still working after 10 seconds".into()));
    assert!((10.0..STILL).contains(&took), "{took}");
    let (got, took) = in_test(&the_box, 0.0, || {
        (ready(&agent, FINISH_STEP, &|| {}), clock::now())
    });
    assert_eq!(got, Err("its terminal hasn't changed in 30 seconds".into()));
    assert!((STILL..FINISH_STEP).contains(&took), "{took}");
}

/// An agent whose app has run out of usage, retrying and so busy, isn't asked, and leaving goes
/// on at once.
#[test]
fn leaving_waits_for_nothing_from_an_agent_that_cant_answer() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({}))]);
        let mut agent = Meta {
            agent: "opencode".into(),
            ..meta(&stub.site)
        };
        with_key(&mut agent);
        save_meta(&agent).unwrap();
        let the_box = boxed(&[("quick-otter-12", RAN_OUT)]);
        let took = in_test(&the_box, 0.0, || {
            leave(Some("quick-otter-12")).unwrap();
            clock::now()
        });
        assert!(took < STILL, "{took}");
        assert!(the_box.lock().unwrap().typed().is_empty());
        assert_eq!(stub.paths(), ["POST /v1/projects/p/leave"]);
        assert!(left_file("quick-otter-12").exists());
    });
}
