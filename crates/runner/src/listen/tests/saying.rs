//! `say` and `press`: a line typed in at once where the app takes one while it works, keys pressed
//! one after the other, and neither waiting for long.

use super::super::clock;
use super::super::saying::{press, say};
use super::{ASKS, BUSY, IDLE, RAN_OUT, boxed, in_test, meta};
use crate::agents::Meta;
use crate::fail::said;
use crate::paths::with_state;

/// How long `say` took for an agent of `app` whose terminal shows `screen`, by the test's clock;
/// what it typed; and why it couldn't, if so.
fn told(app: &str, screen: &str) -> (f64, Vec<String>, Option<String>) {
    let agent = Meta {
        agent: app.into(),
        ..meta("x")
    };
    let the_box = boxed(&[("quick-otter-12", screen)]);
    let (took, done) = in_test(&the_box, 0.0, || {
        let done = say(&agent, "What's next?");
        (clock::now(), done)
    });
    let typed = the_box.lock().unwrap().typed();
    (took, typed, done.err().map(|e| said(&e)))
}

#[test]
fn an_agent_hears_its_person_at_once_and_say_ends_soon() {
    with_state(|_| {
        let (took, typed, wrong) = told("claude", IDLE);
        assert_eq!((typed, wrong), (vec!["What's next?".to_string()], None));
        assert!(took < 15.0, "idle, it has answered: took {took} s");
        let (took, typed, wrong) = told("claude", BUSY);
        assert_eq!((typed, wrong), (vec!["What's next?".to_string()], None));
        assert!(took < 70.0, "it works on: took {took} s");
    });
}

#[test]
fn an_app_that_takes_no_line_while_it_works_is_waited_for() {
    with_state(|_| {
        let (_, typed, wrong) = told("opencode", RAN_OUT);
        assert_eq!(typed, [""; 0]);
        assert!(wrong.unwrap().contains("has been working for 10 minutes"));
    });
}

#[test]
fn nothing_is_typed_while_its_app_asks_something_and_a_key_answers_it() {
    with_state(|_| {
        let (_, typed, wrong) = told("claude", ASKS);
        assert_eq!(typed, [""; 0]);
        assert!(wrong.unwrap().contains("openherd press quick-otter-12 KEY"));
        let the_box = boxed(&[("quick-otter-12", ASKS)]);
        the_box.lock().unwrap().after_key = Some(("Enter", IDLE));
        let keys = ["Down".to_string(), "Enter".to_string()];
        in_test(&the_box, 0.0, || press(&meta("x"), &keys)).unwrap();
        let the_box = the_box.lock().unwrap();
        let pressed = the_box.ran_with(&["send-keys", "--"]);
        let pressed: Vec<_> = pressed.iter().filter_map(|args| args.last()).collect();
        assert_eq!(pressed, ["Down", "Enter"]);
        assert_eq!(the_box.screens["quick-otter-12"], IDLE);
    });
}

#[test]
fn keys_for_a_terminal_that_isnt_running_say_how_to_start_it() {
    let the_box = boxed(&[]);
    let e = in_test(&the_box, 0.0, || press(&meta("x"), &["1".to_string()])).unwrap_err();
    assert!(said(&e).ends_with("isn't running: openherd open quick-otter-12"));
}
