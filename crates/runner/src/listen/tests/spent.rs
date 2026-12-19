//! An agent whose app has run out of usage: what the listener types, and when.

use std::sync::Arc;

use serde_json::json;

use super::listening::{TOLD, direct, listen_until};
use super::stub::{Stub, ok};
use super::{ASKS, IDLE, boxed, meta};
use crate::agents::Meta;
use crate::paths::with_state;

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
