//! Pickers: arrow keys, a number, a click on an option; where the options are drawn; and
//! yes-or-no answers.

use ratatui::text::Line;

use super::{FULL, column_of, drawn, row_of};
use crate::ui::look::{AMBER, beside, strong};
use crate::ui::pick::{Ask, pick_from, said_yes};
use crate::ui::screen::Key;
use crate::ui::sheep::{COLS, standing};

/// The stop question, as Home asks it.
fn stop() -> Ask {
    Ask::new(
        "Stop @brave-fox-91?\nIt finishes its current step, may post a last message\nand leaves herd-e2e-test.",
        &["Stop and leave".into(), "Keep working".into()],
    )
}

#[test]
fn arrows_move_around_enter_and_space_pick() {
    assert_eq!(pick_from(3, 0, Some(Key::Up), 5), (2, false));
    assert_eq!(pick_from(3, 2, Some(Key::Down), 5), (0, false));
    assert_eq!(pick_from(3, 1, Some(Key::Down), 5), (2, false));
    assert_eq!(pick_from(3, 1, Some(Key::Enter), 5), (1, true));
    assert_eq!(pick_from(3, 1, Some(Key::Space), 5), (1, true));
    assert_eq!(pick_from(3, 1, None, 5), (1, false));
    assert_eq!(pick_from(3, 1, Some(Key::F1), 5), (1, false));
}

#[test]
fn a_number_picks_its_option() {
    assert_eq!(pick_from(3, 0, Some(Key::Char('3')), 5), (2, true));
    assert_eq!(pick_from(3, 0, Some(Key::Char('4')), 5), (0, false));
    assert_eq!(pick_from(3, 0, Some(Key::Char('0')), 5), (0, false));
    assert_eq!(pick_from(3, 0, Some(Key::Char('x')), 5), (0, false));
}

#[test]
fn a_click_on_an_option_picks_it() {
    let click = |y| Some(Key::Click { x: 40, y });
    assert_eq!(pick_from(3, 0, click(5), 5), (0, true));
    assert_eq!(pick_from(3, 0, click(7), 5), (2, true));
    assert_eq!(pick_from(3, 1, click(4), 5), (1, false));
    assert_eq!(pick_from(3, 1, click(8), 5), (1, false));
    assert_eq!(
        pick_from(0, 0, Some(Key::Down), 5),
        (0, false),
        "no options"
    );
}

#[test]
fn options_are_drawn_where_clicks_find_them() {
    for above in [Vec::new(), standing(FULL)] {
        let mut ask = stop();
        ask.above.clone_from(&above);
        for chosen in 0..2 {
            let buf = drawn(&ask.lines(chosen), 80, 24);
            for (i, option) in ["Stop and leave", "Keep working"].iter().enumerate() {
                let y = row_of(&buf, option).unwrap();
                let click = Some(Key::Click { x: 10, y });
                assert_eq!(pick_from(2, chosen, click, ask.top()), (i, true));
                let x = column_of(&buf, y, option).unwrap();
                let amber = buf[(x, y)].fg == AMBER;
                assert_eq!(amber, i == chosen, "the one picked is amber");
            }
        }
    }
}

#[test]
fn the_sheep_and_its_words_sit_above_the_question() {
    let mut ask = Ask::new("Pick one to open in this window.", &["@a".into()]);
    ask.above = beside(
        &standing(FULL),
        &[Line::default(), Line::from(strong("Welcome back"))],
    );
    ask.hint = "↑↓ choose · Enter · Esc quits".into();
    let buf = drawn(&ask.lines(0), 60, 20);
    let welcome = row_of(&buf, "Welcome back").unwrap();
    let at = column_of(&buf, welcome, "Welcome back").map(usize::from);
    assert_eq!(at, Some(COLS + 3), "beside the sheep");
    let question = row_of(&buf, "Pick one").unwrap();
    assert_eq!(usize::from(question), ask.above.len() + 1);
    assert_eq!(row_of(&buf, "@a").map(usize::from), Some(ask.top()));
    assert!(row_of(&buf, "Esc quits").unwrap() > question);
}

#[test]
fn enter_alone_is_yes() {
    for yes in ["\n", "y\n", "Y", "yes", " YES \n"] {
        assert!(said_yes(yes), "{yes:?}");
    }
    for no in ["n\n", "no", "yep", "nah"] {
        assert!(!said_yes(no), "{no:?}");
    }
}
