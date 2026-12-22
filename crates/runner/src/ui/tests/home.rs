//! Home: the sheep beside the words when there's room, the key in its box, and what's under it.

use ratatui::buffer::{Buffer, Cell};
use ratatui::style::Color;
use ratatui::text::Line;

use super::{FULL, agent, busy, column_of, drawn, row, row_of, said, several};
use crate::ui::list::Row;
use crate::ui::look::AMBER;
use crate::ui::page::{Page, ago, home, target};
use crate::ui::sheep::{COLS, standing};
use crate::ui::{Now, State};

/// Home's page for `v`, `cols` by `rows`.
fn page(v: &Now, cols: u16, rows: u16) -> Page {
    let page = home(v, &Row::Home, false, &standing(FULL), (cols, rows));
    assert!(page.lines.len() <= usize::from(rows));
    page
}

/// The page on a test screen.
fn home_on(v: &Now, cols: u16, rows: u16) -> Buffer {
    drawn(&page(v, cols, rows).lines, cols, rows)
}

/// Whether a cell is part of the sheep: a space on a color of its own.
fn of_the_sheep(cell: &Cell) -> bool {
    cell.symbol() == " " && cell.bg != Color::Reset && cell.bg != AMBER
}

#[test]
fn from_sixty_columns_the_sheep_is_beside_the_agents_name() {
    for cols in [60, 80, 120] {
        let buf = home_on(&busy(State::Waiting), cols, 30);
        let name = row_of(&buf, "@brave-fox-91").unwrap();
        let at = column_of(&buf, name, "@brave-fox-91").map(usize::from);
        assert_eq!(at, Some(2 + COLS + 3), "{cols}");
        let sheep: Vec<(u16, u16)> = (0..8)
            .flat_map(|y| (0..cols).map(move |x| (x, y)))
            .filter(|&p| of_the_sheep(&buf[p]))
            .collect();
        assert!(sheep.len() > 40, "{cols}: {}", sheep.len());
        let beside = sheep.iter().all(|&(x, _)| usize::from(x) < COLS + 2);
        assert!(beside, "{cols}: only where the sheep is");
    }
}

#[test]
fn below_sixty_columns_there_is_no_sheep() {
    let buf = home_on(&busy(State::Working), 59, 30);
    let name = row_of(&buf, "@brave-fox-91").unwrap();
    assert_eq!(column_of(&buf, name, "@brave-fox-91"), Some(2));
    assert!(!buf.content().iter().any(of_the_sheep));
}

#[test]
fn the_key_is_in_a_box_in_every_window_and_state() {
    let asking = State::Asking("Do you want to proceed".into());
    for state in [
        State::Working,
        State::Waiting,
        asking,
        State::OutOfUsage(Some("\"Resets 3pm\"".into())),
        State::Stopped,
        State::Leaving,
    ] {
        for v in [busy(state.clone()), crowd(&state)] {
            for (cols, rows) in [(80, 23), (60, 11), (200, 60), (89, 23)] {
                let page = page(&v, cols, rows);
                let buf = drawn(&page.lines, cols, rows);
                let y = row_of(&buf, " Enter ").unwrap();
                let x = column_of(&buf, y, " Enter ").unwrap();
                assert_eq!(buf[(x, y)].bg, AMBER, "{state:?}: drawn as a button");
                assert!(!row(&buf, y).contains('…'), "{}", row(&buf, y));
                let (top, last) = (page.key.start, page.key.end - 1);
                let starts = |i: usize, with| page.lines[i].to_string().trim().starts_with(with);
                assert!(starts(top, "╭") && starts(last, "╰"), "{cols}x{rows}");
                assert!((top..=last).contains(&usize::from(y)));
            }
        }
    }
    let starting = page(&busy(State::Starting), 80, 24);
    assert!(starting.key.is_empty(), "nothing to open yet");
}

/// Forty agents doing `state`, in as many projects.
fn crowd(state: &State) -> Now {
    let one = |i| {
        agent(
            &format!("fox-{i}"),
            "Codex",
            &format!("p-{i}"),
            state.clone(),
        )
    };
    Now {
        agents: (0..40).map(one).collect(),
        latest: several().latest,
    }
}

#[test]
fn enter_opens_whats_picked_and_from_home_who_needs_the_person() {
    let v = several();
    let opens = |row: &Row| target(&v, row).map(|a| a.name.as_str());
    assert_eq!(
        opens(&Row::Home),
        Some("quick-cocoa-96"),
        "it asks something"
    );
    assert_eq!(
        opens(&Row::Agent("calm-kiwi-12".into())),
        Some("calm-kiwi-12")
    );
    assert_eq!(opens(&Row::Add), None);
    let mut calm = v.clone();
    calm.agents.remove(2);
    assert_eq!(target(&calm, &Row::Home).unwrap().name, "brave-fox-91");
    // One that left is no one's first: Home then adds an agent.
    calm.agents.retain(|a| !a.state.here());
    assert_eq!(target(&calm, &Row::Home), None);
}

#[test]
fn only_the_latest_few_messages_show_each_on_one_line() {
    let mut v = busy(State::Waiting);
    let long = "A long message, which takes one line all the same. ".repeat(20);
    let one = |i| said("2m", &format!("@who-{i}"), "herd-e2e-test", &long);
    v.latest = Some((0..30).map(one).collect());
    let buf = home_on(&v, 80, 60);
    let names = (0..60).filter(|&y| row(&buf, y).contains("@who-")).count();
    assert_eq!(names, 4);
    let title = row_of(&buf, "Latest in").unwrap();
    assert_eq!(row_of(&buf, "@who-0"), Some(title + 1));
    let title = |v: &Now| row_of(&home_on(v, 80, 60), "Latest in your projects");
    assert_eq!(title(&v), None, "it names the one there is");
    assert!(title(&several()).is_some());
}

#[test]
fn what_isnt_known_yet_isnt_said_to_be_nothing() {
    let mut v = busy(State::Waiting);
    let under = |v: &Now| {
        let buf = home_on(v, 80, 30);
        row(&buf, row_of(&buf, "Latest in").unwrap() + 1)
    };
    v.latest = None;
    let unknown = under(&v);
    v.latest = Some(Vec::new());
    assert_ne!(under(&v), unknown);
}

#[test]
fn words_from_elsewhere_cant_move_the_cursor() {
    let mut v = several();
    v.agents[0].doing = Some("a\x1b[2Jb\nc".into());
    v.latest.as_mut().unwrap()[0].text = "\x07ring".into();
    let lines = page(&v, 80, 40).lines;
    let all: String = lines.iter().map(Line::to_string).collect();
    assert!(!all.chars().any(char::is_control), "{all:?}");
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
