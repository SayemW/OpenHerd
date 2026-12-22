//! Home: the sheep beside the agent's name when there's room, the tabs on the bottom row, clicks
//! on them, and what it shows while `now()` fails.

use std::sync::Mutex;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use ratatui::buffer::Cell;
use ratatui::style::{Color, Modifier};

use super::{FULL, busy, column_of, drawn, row, row_of};
use crate::ui::home::{attempt, home_view, refresh};
use crate::ui::look::{AMBER, GREEN, MUTED};
use crate::ui::page::{ago, state_line};
use crate::ui::screen::Key;
use crate::ui::sheep::{COLS, standing};
use crate::ui::tabs::{Spot, Tab, what};
use crate::ui::{Now, State};

/// Home for `v` on a test screen `cols` by `rows`.
fn home_on(v: &Now, cols: u16, rows: u16) -> ratatui::buffer::Buffer {
    let (lines, _) = home_view(v, &standing(FULL), cols, rows);
    assert_eq!(lines.len(), usize::from(rows));
    drawn(&lines, cols, rows)
}

/// Whether a cell is part of the sheep: a space on a color of its own.
fn of_the_sheep(cell: &Cell) -> bool {
    cell.symbol() == " " && cell.bg != Color::Reset
}

#[test]
fn from_sixty_columns_the_sheep_is_beside_the_agents_name() {
    for cols in [60, 80, 120] {
        let buf = home_on(&busy(State::Waiting(None)), cols, 30);
        let name = row_of(&buf, "@brave-fox-91").unwrap();
        let at = column_of(&buf, name, "@brave-fox-91").map(usize::from);
        assert_eq!(at, Some(COLS + 3), "{cols}");
        let sheep: Vec<(u16, u16)> = (0..8)
            .flat_map(|y| (0..cols).map(move |x| (x, y)))
            .filter(|&p| of_the_sheep(&buf[p]))
            .collect();
        assert!(sheep.len() > 40, "{cols}: {}", sheep.len());
        assert!(
            sheep.iter().all(|&(x, _)| usize::from(x) < COLS),
            "{cols}: only where the sheep is"
        );
    }
}

#[test]
fn below_sixty_columns_there_is_no_sheep() {
    let buf = home_on(&busy(State::Working(Some("Reviewing #64".into()))), 59, 30);
    let name = row_of(&buf, "@brave-fox-91").unwrap();
    assert_eq!(column_of(&buf, name, "@brave-fox-91"), Some(0));
    let beside_the_name = &buf.content()[..8 * 59];
    assert!(!beside_the_name.iter().any(of_the_sheep));
}

#[test]
fn the_tabs_are_on_the_bottom_row_across_its_width() {
    for (cols, rows) in [(80, 24), (100, 40), (60, 8), (40, 10)] {
        let buf = home_on(&busy(State::Waiting(None)), cols, rows);
        let bottom = rows - 1;
        assert!(
            column_of(&buf, bottom, "Claude Code").is_some(),
            "{cols}x{rows}"
        );
        let barred = |y: u16| (0..cols).all(|x| buf[(x, y)].bg != Color::Reset);
        assert!(barred(bottom), "{cols}x{rows}: {}", row(&buf, bottom));
        assert!((0..bottom).all(|y| !barred(y)), "only the bottom row");
        let amber = (0..cols).filter(|&x| buf[(x, bottom)].bg == AMBER).count();
        assert!(amber > 0, "the tab showing is amber");
    }
}

#[test]
fn a_click_on_a_tab_is_for_that_tab() {
    let (cols, rows) = (80, 24);
    let v = busy(State::Waiting(None));
    let (lines, spots) = home_view(&v, &standing(FULL), cols, rows);
    let buf = drawn(&lines, cols, rows);
    let bottom = rows - 1;
    let click = |x: u16, y: u16| what(Some(Key::Click { x, y }), &spots);
    // Where each tab is drawn is where a click on it lands.
    let cli = column_of(&buf, bottom, "Claude Code").unwrap();
    assert_eq!(click(cli, bottom), Some(Tab::Watch));
    for x in (0..cols).filter(|&x| buf[(x, bottom)].bg == AMBER) {
        assert_eq!(click(x, bottom), Some(Tab::Home));
    }
    let last = (0..cols)
        .rev()
        .find(|&x| buf[(x, bottom)].symbol() != " ")
        .unwrap();
    assert_eq!(click(last, bottom), Some(Tab::Close));
    assert_eq!(click(0, bottom), None, "the name is no tab");
    assert_eq!(click(cli + 30, bottom), None, "between the tabs and stop");
    // Each spot holds whole cells of its tab, side by side.
    let on_bar = |s: &&Spot| s.rows == (usize::from(bottom), usize::from(bottom));
    let tabs: Vec<&Spot> = spots.iter().filter(on_bar).collect();
    for pair in tabs.windows(2) {
        assert!(pair[0].to < pair[1].from);
    }
    assert_eq!(tabs.last().map(|s| s.to), Some(usize::from(cols) - 1));
}

#[test]
fn keys_on_home_watch_or_stop() {
    let none = what(Some(Key::F1), &[]);
    assert_eq!(none, None, "F1 is Home, which shows");
    assert_eq!(what(Some(Key::F2), &[]), Some(Tab::Watch));
    assert_eq!(what(Some(Key::Enter), &[]), Some(Tab::Watch));
    assert_eq!(what(Some(Key::CtrlC), &[]), Some(Tab::Close));
    assert_eq!(what(Some(Key::Char('q')), &[]), None);
    assert_eq!(what(None, &[]), None);
}

#[test]
fn the_state_line_is_amber_when_it_needs_you_green_when_it_works() {
    let color = |state: State| state_line(&busy(state)).spans[0].style.fg;
    assert_eq!(
        color(State::Asking("Do you want to proceed".into())),
        Some(AMBER)
    );
    assert_eq!(color(State::OutOfUsage(None)), Some(AMBER));
    let spent = state_line(&busy(State::OutOfUsage(Some("\"Resets 3pm\"".into()))));
    assert_eq!(spent.spans.len(), 2, "and when the app says it comes back");
    assert_eq!(color(State::Working(None)), Some(GREEN));
    assert_eq!(color(State::Waiting(None)), Some(GREEN));
    assert_eq!(color(State::Stopped), Some(MUTED));
    assert_eq!(color(State::Starting), Some(MUTED));
    let working = state_line(&busy(State::Working(None)));
    assert!(working.spans[0].style.add_modifier.contains(Modifier::BOLD));
    let status = |state: State| state_line(&busy(state)).spans.len();
    assert_eq!(status(State::Working(Some("x".into()))), 2);
    assert_eq!(status(State::Working(Some(String::new()))), 1);
    assert_eq!(status(State::Waiting(Some("x".into()))), 2);
}

#[test]
fn the_key_that_opens_the_agents_app_is_in_a_box() {
    for state in [
        State::Working(None),
        State::Waiting(None),
        State::Asking("Do you want to proceed".into()),
        State::OutOfUsage(None),
        State::Stopped,
    ] {
        let mut v = busy(state.clone());
        // Also on a small window, and the narrowest with a sheep; and with more than fits.
        for (cols, rows, others) in [(80, 24, 2), (60, 12, 2), (200, 60, 0), (80, 24, 40)] {
            v.others = vec![busy(State::Waiting(None)).others[0].clone(); others];
            let buf = home_on(&v, cols, rows);
            let y = row_of(&buf, "Press Enter").unwrap();
            let x = column_of(&buf, y, "Press Enter").unwrap();
            assert_eq!(buf[(x, y)].bg, AMBER, "{state:?}: drawn as a button");
            let line = row(&buf, y);
            assert!(!line.contains('…'), "{line}");
            assert!(cols < 80 || line.contains(&v.cli), "{line}");
            let edges = |y: u16| (buf[(1, y)].symbol(), buf[(cols - 2, y)].symbol());
            assert_eq!(edges(y - 1), ("╭", "╮"), "{cols}x{rows}");
            assert_eq!(edges(y), ("│", "│"), "{cols}x{rows}");
            assert_eq!(edges(y + 1), ("╰", "╯"), "{cols}x{rows}");
        }
    }
    let starting = home_on(&busy(State::Starting), 80, 24);
    assert_eq!(
        row_of(&starting, "Press Enter"),
        None,
        "nothing to open yet"
    );
}

#[test]
fn the_box_comes_right_after_the_latest_messages_however_tall_the_window() {
    let mut v = busy(State::Waiting(None));
    for said in &mut v.latest {
        said.text = "A long message, which takes one row all the same. ".repeat(20);
    }
    for rows in [24, 60] {
        let buf = home_on(&v, 80, rows);
        let title = row_of(&buf, "Latest in").unwrap();
        let last = title + u16::try_from(v.latest.len()).unwrap();
        // A blank row, the box's edge, then the key.
        assert_eq!(row_of(&buf, "Press Enter"), Some(last + 3), "{rows} rows");
        let others = row_of(&buf, "Also on this computer").unwrap();
        assert!(others > last + 3, "this window's agent comes first");
    }
}

#[test]
fn a_click_in_the_box_opens_the_agents_app_too() {
    // In a box, and on its own line in a window too small for one.
    for (cols, rows, edge) in [(80, 24, 1), (60, 8, 0)] {
        let v = busy(State::Waiting(None));
        let (lines, spots) = home_view(&v, &standing(FULL), cols, rows);
        let buf = drawn(&lines, cols, rows);
        let key = row_of(&buf, "Press Enter").unwrap();
        let click = |x: u16, y: u16| what(Some(Key::Click { x, y }), &spots);
        for y in key - edge..=key + edge {
            assert_eq!(click(0, y), Some(Tab::Watch));
            assert_eq!(click(cols - 1, y), Some(Tab::Watch));
        }
        assert_eq!(click(5, key - edge - 1), None, "above it");
        assert_eq!(click(5, key + edge + 1), None, "below it");
    }
    let (_, spots) = home_view(&busy(State::Starting), &standing(FULL), 80, 24);
    let anywhere = (0..23).filter_map(|y| what(Some(Key::Click { x: 5, y }), &spots));
    assert_eq!(anywhere.count(), 0, "no app to open yet");
}

#[test]
fn words_from_elsewhere_cant_move_the_cursor() {
    let mut v = busy(State::Working(Some("a\x1b[2Jb\nc".into())));
    v.latest[0].text = "\x07ring".into();
    let (lines, _) = home_view(&v, &standing(FULL), 80, 30);
    let all: String = lines.iter().map(ToString::to_string).collect();
    assert!(!all.chars().any(char::is_control), "{all:?}");
}

#[test]
fn a_small_screen_still_has_its_tabs_last() {
    let v = busy(State::Waiting(None));
    let (lines, _) = home_view(&v, &standing(FULL), 80, 8);
    assert_eq!(lines.len(), 8);
    assert!(lines[7].to_string().contains("Claude Code"));
}

#[test]
fn home_keeps_what_it_last_knew_when_now_fails() {
    let seen = Mutex::new(busy(State::Starting));
    let calls = Mutex::new(0);
    let (done, gone) = mpsc::channel();
    let working = busy(State::Working(None));
    let (seen_there, calls_there, working_there) = (&seen, &calls, &working);
    thread::scope(|s| {
        s.spawn(move || {
            let now = || {
                let mut n = calls_there.lock().unwrap();
                *n += 1;
                (*n == 2).then(|| working_there.clone()) // the second call works, no other
            };
            refresh(now, seen_there, &gone, Duration::from_millis(10));
        });
        // Until it has asked a few times: a busy computer takes longer.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while *calls.lock().unwrap() <= 3 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        done.send(()).unwrap();
    });
    assert!(*calls.lock().unwrap() > 3);
    assert_eq!(*seen.lock().unwrap(), working);
}

#[test]
fn a_now_that_panics_gives_nothing() {
    let v = busy(State::Starting);
    assert_eq!(attempt(&|| v.clone()), Some(v));
    let failing = || -> Now { panic!("the site is down") };
    assert_eq!(attempt(&failing), None);
}

#[test]
fn times_ago_read_in_a_few_letters() {
    for (seconds, want) in [
        (-5.0, "now"),
        (59.0, "now"),
        (60.0, "1m"),
        (3599.0, "59m"),
        (3600.0, "1h"),
        (86_399.0, "23h"),
        (86_400.0, "1d"),
    ] {
        assert_eq!(ago(seconds), want, "{seconds}");
    }
}
