//! What each agent here is doing, as the screens and `status` say it.

use super::super::here::state;
use super::super::terminal::Seen;
use crate::agents::Meta;
use crate::ui::State;

/// A terminal that shows `screen`.
fn shows(screen: &str) -> Seen {
    Seen {
        screen: screen.into(),
        question: None,
    }
}

#[test]
fn an_app_out_of_usage_shows_as_such_with_when_it_comes_back() {
    let agent = |app: &str| Meta {
        name: "quick-otter-12".into(),
        agent: app.into(),
        ..Meta::default()
    };
    let quota = "> Reply with the single word hi.\n\n⚠ You've reached your Antigravity \
                 Starter Quota quota limit. Resets Dec 22 at 8:04 AM.\n────────\n>\n";
    assert_eq!(
        state(&agent("antigravity"), Some(&shows(quota))),
        State::OutOfUsage(Some("\"Resets Dec 22 at 8:04 AM\"".into()))
    );
    // OpenCode retrying shows itself at work: its usage has run out all the same.
    let retrying = "Free usage exceeded, subscribe to Go [retrying in 1h 12m attempt #1] esc \
                    interrupt\n";
    let opencode = state(&agent("opencode"), Some(&shows(retrying)));
    assert_eq!(
        opencode,
        State::OutOfUsage(Some("\"retrying in 1h 12m\"".into()))
    );
    assert_eq!(
        state(&agent("opencode"), Some(&shows("Free usage exceeded\n"))),
        State::OutOfUsage(None)
    );
    let idle = "╭────╮\n│ > \n╰────╯\n  ? for shortcuts\n";
    assert_eq!(state(&agent("claude"), Some(&shows(idle))), State::Waiting);
    assert_eq!(state(&agent("claude"), None), State::Stopped);
}
