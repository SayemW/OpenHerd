//! An agent whose app has run out of usage: what the listener types, and when.

use std::sync::Arc;

use serde_json::json;

use super::super::kept::usage_file;
use super::super::spent::spent;
use super::listening::{TOLD, listen_until, messages};
use super::stub::{Stub, ok};
use super::{ASKS, IDLE, boxed, meta};
use crate::agents::Meta;
use crate::paths::{with_state, write_private};

/// An app out of usage can't answer: its person hears of it once, and it hears a line every half
/// hour, of its messages or of where it stopped, so it goes on by itself once it's back.
#[test]
fn an_agent_out_of_usage_hears_seldom_and_its_person_once() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
        // No time to be back at: a stated one is tried at that time, which the time zone moves.
        let out = "● You've hit your session limit\n\n❯ \n";
        let the_box = boxed(&[("quick-otter-12", out)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 2500, |heard| {
            messages(heard);
            let more = Arc::clone(heard);
            let again = Box::new(move || messages(&more));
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

/// Grok Build's menu once its usage ran out, where Enter picks an upgrade.
const MENU: &str = "  ┃  You hit your free usage limit.\n  ┃  1 (○) Upgrade to SuperGrok\n  \
                    Tab:next answer  │  Shift+x:dismiss\n";

/// Its person has half an hour to answer the menu: then the app's own key closes it, and the
/// agent hears the line.
#[test]
fn a_menu_about_usage_is_closed_once_left_for_half_an_hour() {
    with_state(|_| {
        let stub = Stub::start();
        let grok = Meta {
            agent: "grok".into(),
            ..meta(&stub.site)
        };
        let the_box = boxed(&[("quick-otter-12", MENU)]);
        the_box.lock().unwrap().after_key = Some(("X", IDLE));
        listen_until(&the_box, &grok, 900, |_| ());
        let the_box = the_box.lock().unwrap();
        assert_eq!(the_box.ran_with(&["send-keys", "X"]).len(), 1);
        let (typed, at) = (the_box.typed(), the_box.typed_at());
        assert_eq!(typed.len(), 1, "{typed:?}");
        assert!(typed[0].contains("usage had run out"), "{typed:?}");
        assert!(at[0] >= 10_000.0 + 1800.0, "{at:?}");
    });
}

/// A menu that stays up, or a question of an app whose key isn't known, is its person's.
#[test]
fn nothing_is_typed_while_a_menu_is_up() {
    with_state(|_| {
        let stub = Stub::start();
        let out = format!("● You've hit your weekly limit · resets Dec 22\n{ASKS}");
        for (app, screen, keys) in [("grok", MENU, 1), ("claude", out.as_str(), 0)] {
            let agent = Meta {
                agent: app.into(),
                ..meta(&stub.site)
            };
            let the_box = boxed(&[("quick-otter-12", screen)]);
            listen_until(&the_box, &agent, 900, |_| ());
            let the_box = the_box.lock().unwrap();
            assert!(the_box.typed().is_empty(), "{:?}", the_box.typed());
            let pressed = the_box.ran_with(&["send-keys"]).len();
            assert_eq!(pressed > 0, keys > 0, "{app}: {pressed}");
        }
    });
}

/// Claude Code out of usage for 72 minutes, and the terminal once the line was typed and answered.
const UNTIL: &str = "● You've hit your session limit · resets in 1h 12m\n\n❯ \n";
const ANSWERED: &str = "● You've hit your session limit · resets in 1h 12m\n\n\
                        ❯ [OpenHerd runner] Your usage had run out, and you stopped there.\n\n\
                        ● Back to the parser.\n\n❯ \n";

/// At the time its app said, it hears the line, not up to half an hour later; the old words still
/// on its screen don't count once it was typed.
#[test]
fn it_goes_on_at_the_time_its_app_said() {
    with_state(|_| {
        let stub = Stub::start();
        let the_box = boxed(&[("quick-otter-12", UNTIL)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 2600, |heard| {
            let heard = Arc::clone(heard);
            let told = Box::new(move || {
                let told = heard.out_of_usage();
                assert!(told.starts_with("&out_of_usage=true&back_at="), "{told}");
            });
            the_box.lock().unwrap().raise.push((3, told));
        });
        let the_box = the_box.lock().unwrap();
        let at = the_box.typed_at();
        let back = 10_000.0 + 72.0 * 60.0;
        assert!(
            at.iter().any(|t| (back + 60.0..back + 120.0).contains(t)),
            "{at:?} {notes:?}"
        );
    });
}

/// The app says when its usage is back, so a message, or its listener started again, doesn't have
/// it asked before the first half hour is over.
#[test]
fn it_is_not_asked_at_once_when_its_app_says_when() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
        let the_box = boxed(&[("quick-otter-12", UNTIL)]);
        listen_until(&the_box, &meta(&stub.site), 1200, messages);
        let the_box = the_box.lock().unwrap();
        let at = the_box.typed_at();
        assert!(!at.is_empty(), "it hears of the message in time");
        assert!(at[0] >= 10_000.0 + 1800.0, "{at:?}");
    });
}

/// An update starts the listener again, before the app has drawn its conversation: what the last
/// one knew holds meanwhile, for the agent, its person and OpenHerd.
#[test]
fn a_listener_started_again_knows_it_is_out() {
    with_state(|_| {
        let stub = Stub::start();
        stub.answer(vec![ok(json!({"count": 2, "direct": 1, "last": 9}))]);
        let agent = meta(&stub.site);
        listen_until(&boxed(&[("quick-otter-12", UNTIL)]), &agent, 9, |_| ());
        let the_box = boxed(&[("quick-otter-12", "\n")]);
        the_box.lock().unwrap().draws = Some((8, UNTIL));
        let notes = listen_until(&the_box, &agent, 40, |heard| {
            messages(heard);
            let heard = Arc::clone(heard);
            // Before the first look at its terminal.
            let told = Box::new(move || {
                let told = heard.out_of_usage();
                assert!(told.starts_with("&out_of_usage=true&back_at="), "{told}");
            });
            the_box.lock().unwrap().raise.push((1, told));
        });
        let typed = the_box.lock().unwrap().typed();
        assert!(typed.is_empty(), "{typed:?}");
        assert!(!notes.iter().any(|n| n.contains("usage")), "{notes:?}");
    });
}

/// Its usage came back while no listener ran: the agent hears so at once.
#[test]
fn a_time_that_passed_meanwhile_counts() {
    with_state(|_| {
        let stub = Stub::start();
        let kept = json!({"since": 1000.0, "back": "resets in 1h 12m", "back_at": 9000.0,
                          "last_wake": 2000.0});
        write_private(&usage_file("quick-otter-12"), &kept.to_string()).unwrap();
        let the_box = boxed(&[("quick-otter-12", UNTIL)]);
        listen_until(&the_box, &meta(&stub.site), 9, |_| ());
        let typed = the_box.lock().unwrap().typed();
        assert_eq!(typed.len(), 1, "{typed:?}");
        assert!(typed[0].contains("usage had run out"), "{typed:?}");
    });
}

/// An app that doesn't say it's out once it had time to draw its screen has usage again.
#[test]
fn what_was_kept_goes_once_it_has_usage() {
    with_state(|_| {
        let stub = Stub::start();
        let file = usage_file("quick-otter-12");
        listen_until(
            &boxed(&[("quick-otter-12", UNTIL)]),
            &meta(&stub.site),
            9,
            |_| (),
        );
        assert!(file.exists());
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        let notes = listen_until(&the_box, &meta(&stub.site), 60, |_| ());
        assert!(
            notes.iter().any(|n| n.contains("has usage again")),
            "{notes:?}"
        );
        assert!(!file.exists());
    });
}

/// Words from before the last line typed are old: only what came after says how it is now.
#[test]
fn old_words_do_not_keep_it_out() {
    let agent = meta("http://127.0.0.1:1");
    assert!(spent(&agent, UNTIL).is_some());
    assert!(spent(&agent, ANSWERED).is_none());
    let again = format!("{ANSWERED}● You've hit your session limit · resets 9pm\n\n❯ \n");
    let said = spent(&agent, &again).unwrap();
    assert_eq!(said.back.as_deref(), Some("resets 9pm"));
}

/// A conversation opened again shows an earlier limit above the newest, with the person's words
/// between them: the newest says when its usage is back.
#[test]
fn the_newest_limit_says_when_it_is_back() {
    let codex = Meta {
        agent: "codex".into(),
        ..meta("http://127.0.0.1:1")
    };
    let limit =
        |at| format!("■ You've hit your usage limit. Upgrade to Plus, or try again at {at}.");
    let screen = format!(
        "{}\n\n› You're back in the project. Carry on.\n\n{}\n\n› \n",
        limit("7:28 PM"),
        limit("12:28 AM")
    );
    let said = spent(&codex, &screen).unwrap();
    assert_eq!(said.back.as_deref(), Some("try again at 12:28 AM"));
}

/// What each app writes when its usage runs out, and what none of them does.
#[test]
fn each_apps_words_are_known() {
    for (app, words) in [
        (
            "claude",
            "You've hit your weekly limit · resets Dec 25 at 3pm",
        ),
        ("claude", "You've reached your Opus limit · resets 3pm"),
        (
            "codex",
            "■ You've hit your usage limit. Try again at 3:04 PM.",
        ),
        (
            "codex",
            "You've reached your spend limit. Contact your administrator",
        ),
        (
            "codex",
            "Your workspace is out of credits. Add credits to continue.",
        ),
        (
            "antigravity",
            "You've reached your quota limit. Resets in 82h27m25s.",
        ),
        ("antigravity", "Out of AI credits"),
        ("grok", "You hit your free usage limit."),
        ("grok", "You hit your weekly limit."),
        ("grok", "You've hit your spending cap."),
        (
            "copilot",
            "You've hit your session rate limit. Please wait for your limit to reset",
        ),
        ("copilot", "You've reached your weekly rate limit."),
        (
            "copilot",
            "You've reached your additional usage limit for your plan.",
        ),
        (
            "copilot",
            "You've run out of your included AI credits for the month.",
        ),
        (
            "opencode",
            "Free usage exceeded, subscribe to Go [retrying in 1h 12m attempt #1]",
        ),
        (
            "opencode",
            "OpenCode Go weekly usage limit reached. Switch to a free model",
        ),
        ("opencode", "Workspace usage limit reached."),
    ] {
        let agent = Meta {
            agent: app.into(),
            ..meta("http://127.0.0.1:1")
        };
        let screen = format!("{words}\n\n> \n");
        assert!(spent(&agent, &screen).is_some(), "{app}: {words}");
        let fine = "Added a rate limit to the parser, with tests.\n\n> \n";
        assert!(spent(&agent, fine).is_none(), "{app}");
    }
}
