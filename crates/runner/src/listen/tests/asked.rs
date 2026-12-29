//! What an agent asks its person: left in its folder, read with the terminals, told once on the
//! desktop unless the person's own app has it in hand, and gone once someone answered.

use super::super::asked::{ask, question};
use super::super::saying::say;
use super::super::terminal::looks;
use super::listening::listen_until;
use super::stub::Stub;
use super::{BUSY, IDLE, boxed, in_test, meta};
use crate::fail::said;
use crate::paths::{path, with_state};
use crate::run::QUESTION;

#[test]
fn a_question_is_left_in_the_agents_folder_from_anywhere_in_it() {
    with_state(|state| {
        let folder = state.join("quick-otter-12");
        let deep = folder.join("repo/src");
        std::fs::create_dir_all(&deep).unwrap();
        let wrong = ask(&deep, "Phones too?").unwrap_err();
        assert!(
            said(&wrong).contains("in your own folder"),
            "not an agent's"
        );
        std::fs::create_dir(folder.join(".openherd")).unwrap();
        std::fs::write(folder.join(".openherd/token"), "herd_gate_x\n").unwrap();
        assert!(ask(&deep, "  ").is_err());
        ask(&deep, "Phones too?").unwrap();
        ask(&folder, "Which name?\n").unwrap();
        let left = std::fs::read_to_string(folder.join(QUESTION)).unwrap();
        assert_eq!(left, "Phones too?\nWhich name?\n", "both wait");
    });
}

#[test]
fn a_question_is_shown_as_words_alone() {
    assert_eq!(question(" \n"), None);
    let asks = question("Phones\n too?\x1b[2J\x07 ok\n");
    assert_eq!(asks.as_deref(), Some("Phones too? [2J ok"));
}

#[test]
fn an_answer_takes_the_question_away() {
    with_state(|_| {
        let the_box = boxed(&[("quick-otter-12", IDLE)]);
        the_box.lock().unwrap().question = "Phones too?\n".into();
        in_test(&the_box, 0.0, || {
            let asks = |on: &str| looks().get(on).and_then(|s| s.question.clone());
            assert_eq!(asks("quick-otter-12").as_deref(), Some("Phones too?"));
            say(&meta("x"), "Yes, both").unwrap();
            assert_eq!(asks("quick-otter-12"), None);
        });
        assert_eq!(the_box.lock().unwrap().typed(), ["Yes, both"]);
    });
}

#[test]
fn the_person_hears_of_a_question_once_unless_their_app_has_it_in_hand() {
    with_state(|_| {
        let stub = Stub::start();
        let agent = meta(&stub.site);
        std::fs::create_dir_all(path(&["agents"])).unwrap();
        let told = |notes: &[String]| {
            let asks = |n: &&String| n.ends_with("asks its person something");
            notes.iter().filter(asks).count()
        };
        let asking = || {
            let the_box = boxed(&[("quick-otter-12", BUSY)]);
            the_box.lock().unwrap().question = "Phones too?\n".into();
            the_box
        };
        assert_eq!(told(&listen_until(&asking(), &agent, 60, |_| {})), 1);
        // The listener starts at 10,000. The app that heard just then has ten minutes to answer.
        for (heard, times) in [(10_000, 0), (9_300, 1)] {
            let kept = format!(r#"{{"need":"Question(\"Phones too?\")","at":{heard},"screen":0}}"#);
            std::fs::write(path(&["agents", "quick-otter-12.told"]), kept).unwrap();
            let notes = listen_until(&asking(), &agent, 60, |_| {});
            assert_eq!(told(&notes), times, "heard at {heard}");
        }
    });
}
