//! Typing a line into the agent's terminal: Enter once more when its app kept the line in its
//! input box, and only then.

use super::super::terminal::type_in;
use super::{ASKS, IDLE, Shared, boxed, in_test, meta};
use crate::agents::Meta;

/// What the listener types.
const LINE: &str = "[OpenHerd runner] 2 new messages on OpenHerd (1 for you directly). Read them \
                    with read_inbox when it suits you.";

/// Codex once it read the line and its Enter in one go, as a paste: the line, and a new empty
/// one, in its input box (wrapped here at 60 columns).
const KEPT: &str = "• Worked for 2s\n────\n› [OpenHerd runner] 2 new messages on OpenHerd (1 for \
                    you\n  directly). Read them with read_inbox when it suits you.\n\n────\n  \
                    gpt · /home/agent\n  ? for shortcuts\n";

/// Codex once it took the line: in its history above, and at work on it.
const TAKEN: &str = "› [OpenHerd runner] 2 new messages on OpenHerd (1 for you directly). Read \
                     them with read_inbox when it suits you.\n• Working (1s • esc to \
                     interrupt)\n────\n› Ask Codex to do anything\n────\n  ? for shortcuts\n";

/// How many times Enter was pressed after typing `LINE` into a terminal showing `screen` (none:
/// not running).
fn enters(screen: Option<&str>) -> usize {
    let agent = Meta {
        agent: "codex".into(),
        ..meta("x")
    };
    let screens: Vec<(&str, &str)> = screen.map(|s| ("quick-otter-12", s)).into_iter().collect();
    let the_box: Shared = boxed(&screens);
    in_test(&the_box, 0.0, || type_in(&agent, LINE));
    let the_box = the_box.lock().unwrap();
    assert_eq!(the_box.typed(), [LINE]);
    the_box.ran_with(&["send-keys", "Enter"]).len()
}

#[test]
fn an_app_that_kept_the_line_in_its_input_box_gets_enter_once_more() {
    assert_eq!(enters(Some(KEPT)), 2, "once more, and only once");
}

#[test]
fn an_app_that_took_the_line_or_asks_something_gets_one_enter() {
    assert_eq!(enters(Some(TAKEN)), 1, "at work on it");
    assert_eq!(enters(Some(IDLE)), 1, "its input box doesn't show the line");
    let asks = format!("{KEPT}{ASKS}");
    assert_eq!(enters(Some(&asks)), 1, "Enter would answer for its person");
    assert_eq!(enters(None), 1, "its terminal isn't running");
}
