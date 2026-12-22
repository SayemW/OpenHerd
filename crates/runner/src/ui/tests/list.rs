//! The list of agents: beside Home or across a small window, and going through it.

use termina::event::{KeyCode, Modifiers, MouseEventKind};

use super::keys::mouse;
use super::window::Shown;
use super::{busy, column_of, row, row_of, several};
use crate::ui::list::{Row, wide};
use crate::ui::look::INK;
use crate::ui::{Now, State};

#[test]
fn arrows_go_through_the_rows_and_around() {
    for (cols, home) in [(120, 1), (80, 0)] {
        let mut shown = Shown::new(several(), cols, 34);
        let start = shown.picked();
        let mut seen = vec![start.clone()];
        // Its four agents, and adding one.
        for _ in 0..4 + home {
            shown.press(KeyCode::Down);
            let picked = shown.picked();
            assert_eq!(picked.len(), 1);
            assert!(!seen.contains(&picked), "{picked:?}");
            seen.push(picked);
        }
        shown.press(KeyCode::Down);
        assert_eq!(shown.picked(), start, "around");
        shown.press(KeyCode::Up);
        assert_eq!(shown.picked(), *seen.last().unwrap());
    }
}

#[test]
fn the_wheel_goes_through_the_rows_and_stops_at_the_ends() {
    let mut shown = Shown::new(several(), 120, 34);
    let mut wheel = |kind, times| {
        for _ in 0..times {
            shown.window.act(mouse(kind, 50, 20, Modifiers::NONE));
        }
        shown.picked().concat()
    };
    assert!(wheel(MouseEventKind::ScrollUp, 3).contains("Home"));
    assert!(wheel(MouseEventKind::ScrollDown, 1).contains("Add an agent"));
    assert!(wheel(MouseEventKind::ScrollDown, 30).contains("calm-kiwi-12"));
}

#[test]
fn the_name_over_the_list_is_in_big_letters_where_theres_room() {
    let letters = |cols, rows, v: Now| {
        let buf = Shown::new(v, cols, rows).see();
        let ink = |&(x, y): &(u16, u16)| buf[(x, y)].symbol() == " " && buf[(x, y)].bg == INK;
        let all = (0..30).flat_map(|x| (0..rows).map(move |y| (x, y)));
        let big = all.filter(ink).count() > 100;
        assert_ne!(big, row_of(&buf, "OpenHerd").is_some(), "one of the two");
        big
    };
    assert!(letters(120, 34, several()));
    assert!(!letters(120, 26, several()), "the agents come first");
    assert!(!letters(80, 34, several()), "a small window has a line");
}

#[test]
fn the_row_thats_picked_is_always_on_the_screen() {
    let mut v = several();
    let one = v.agents[0].clone();
    v.agents = (0..40)
        .map(|i| {
            let mut a = one.clone();
            a.name = format!("fox-{i}");
            a
        })
        .collect();
    for cols in [80, 120] {
        let mut shown = Shown::new(v.clone(), cols, 24);
        for _ in 0..45 {
            shown.press(KeyCode::Down);
            assert_eq!(shown.picked().len(), 1);
        }
    }
}

#[test]
fn a_wide_window_lists_every_agent_beside_home() {
    let mut shown = Shown::new(several(), 120, 34);
    let buf = shown.see();
    let mut last = 0;
    for name in [
        "Home",
        "brave-fox-91",
        "cosy-sprout-66",
        "quick-cocoa-96",
        "calm-kiwi-12",
    ] {
        let y = (0..34).find(|&y| column_of(&buf, y, name).is_some_and(|x| x < 30));
        assert!(y.is_some_and(|y| y > last), "{name}");
        last = y.unwrap();
    }
    let rule = (0..33).all(|y| buf[(30, y)].symbol() == "│");
    assert!(rule, "a line between them");
    assert!(row_of(&buf, " Enter ").is_some(), "Home is there too");
}

#[test]
fn a_small_window_shows_the_agents_across_it_or_the_one_there_is() {
    let mut shown = Shown::new(several(), 80, 24);
    let buf = shown.see();
    let y = row_of(&buf, "brave-fox-91").unwrap();
    let line = row(&buf, y);
    assert!(
        line.contains("herd-e2e-test") && line.contains("Reviewing PR #64"),
        "{line}"
    );
    assert!(line.trim_end().ends_with("working"), "{line}");
    assert!(row_of(&buf, "The map draws now").is_some());
    assert_eq!(shown.picked().len(), 1, "one is picked from the start");
    // Alone, an agent gets the page.
    let mut alone = Shown::new(busy(State::Working), 80, 24);
    let buf = alone.see();
    assert!(row_of(&buf, "@brave-fox-91").is_some());
    assert!(row_of(&buf, " Enter ").is_some());
    assert!(alone.picked().is_empty());
}

#[test]
fn a_row_shows_it_was_cut_only_where_it_was() {
    let mut v = several();
    v.agents[0].project = "a-project-with-a-very-long-name".into();
    v.agents[0].name = "an-agent-with-a-really-long-name".into();
    v.agents[1].doing = Some("Drawing the tide map".into());
    let line = |cols: usize, i: usize| {
        let of = Some(Row::Agent(v.agents[i].name.clone()));
        let all = wide(&v, &Row::Add, cols);
        let row = all.iter().find(|e| e.row == of);
        row.map(|e| e.line.to_string()).unwrap()
    };
    assert!(!line(60, 1).contains('…'), "{}", line(60, 1));
    assert!(line(80, 1).contains("Drawing"), "{}", line(80, 1));
    assert!(line(60, 0).contains('…'), "its names don't fit");
}

#[test]
fn a_list_that_doesnt_fit_says_how_many_are_below() {
    let mut v = several();
    let one = v.agents[0].clone();
    v.agents = (0..40)
        .map(|i| {
            let mut a = one.clone();
            a.name = format!("fox-{i}-");
            a
        })
        .collect();
    for (cols, rows) in [(60, 18), (80, 24), (120, 34)] {
        let mut shown = Shown::new(v.clone(), cols, rows);
        for i in 0..40 {
            while !shown.picked().concat().contains(&format!("fox-{i}-")) {
                shown.press(KeyCode::Down);
            }
            let buf = shown.see();
            let sees = |i: usize| row_of(&buf, &format!("fox-{i}-")).is_some();
            let below = (i..40).filter(|&i| !sees(i)).count();
            let says = row_of(&buf, "  ↓ ").map(|y| row(&buf, y));
            if below == 0 {
                assert_eq!(says, None);
            } else {
                assert!(says.unwrap().contains(&format!("↓ {below} more")));
            }
        }
    }
}

#[test]
fn a_project_never_shows_without_a_message() {
    for rows in 10..34 {
        let buf = Shown::new(several(), 80, rows).see();
        let titles = (0..rows).filter(|&y| row(&buf, y).contains("agents online"));
        for y in titles {
            assert!(row(&buf, y + 1).contains('@'), "{rows} rows");
        }
    }
}
