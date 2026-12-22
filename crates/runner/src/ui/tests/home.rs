//! Home: the sheep beside the words when there's room, the key in its box, and what's under it.

use ratatui::buffer::{Buffer, Cell};
use ratatui::style::{Color, Modifier};
use ratatui::text::Line;

use super::{FULL, agent, busy, column_of, drawn, project, row, row_of, said, several};
use crate::ui::list::Row;
use crate::ui::look::AMBER;
use crate::ui::page::{Page, ago, home, target};
use crate::ui::projects::MESSAGES;
use crate::ui::sheep::{COLS, standing};
use crate::ui::{Now, Said, State};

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
        let sheep: Vec<(u16, u16)> = (2..10)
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
    let news = || vec![said("9m", "@old-owl-3", "The map draws now")];
    Now {
        agents: (0..40).map(one).collect(),
        projects: (0..40)
            .map(|i| project(&format!("p-{i}"), news()))
            .collect(),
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

/// `n` messages, each of one very long line.
fn long(n: usize) -> Vec<Said> {
    let text = "A long message, which takes one line all the same. ".repeat(20);
    let one = |i| said("2m", &format!("@who-{i}"), &text);
    (0..n).map(one).collect()
}

/// How many rows have `text`.
fn rows_with(buf: &Buffer, text: &str) -> usize {
    let rows = 0..buf.area.height;
    rows.filter(|&y| row(buf, y).contains(text)).count()
}

#[test]
fn only_the_latest_messages_show_each_on_one_line() {
    let mut v = busy(State::Waiting);
    v.projects[0].latest = Ok(long(30));
    let buf = home_on(&v, 80, 60);
    assert_eq!(rows_with(&buf, "@who-"), MESSAGES);
    let title = row_of(&buf, "Latest in").unwrap();
    assert_eq!(row_of(&buf, "@who-0"), Some(title + 1));
}

#[test]
fn each_project_has_its_agents_and_messages_under_its_name() {
    let v = several();
    let buf = home_on(&v, 89, 40);
    let at = |text| row_of(&buf, text).unwrap_or_else(|| panic!("no {text}"));
    let order = [
        at("openherd.ai/p/herd-e2e-test"),
        at("Reviewing PR #64"),
        at("PR #69 is ready"),
        at("openherd.ai/p/tidepool"),
        at("The map draws now"),
    ];
    assert!(order.is_sorted(), "{order:?}");
    // The names of the agents here are in bold, so what they said stands out.
    let bold = |text| {
        let y = at(text);
        let x = column_of(&buf, y, "@").unwrap();
        buf[(x, y)].modifier.contains(Modifier::BOLD)
    };
    assert!(bold("I'll check #64") && !bold("PR #69 is ready"));
}

#[test]
fn projects_share_the_rows_there_are() {
    let mut v = several();
    v.projects[0].latest = Ok(long(30));
    v.projects[1].latest = Ok(vec![said("9m", "@old-owl-3", "The map draws now")]);
    let shown = |rows| rows_with(&home_on(&v, 89, rows), "@who-");
    assert!(
        shown(30) > 0 && shown(30) < shown(36),
        "more room, more messages"
    );
    assert_eq!(shown(60), MESSAGES, "never more than a few");
    for rows in 20..60 {
        let buf = home_on(&v, 89, rows);
        assert!(
            row_of(&buf, "The map draws now").is_some(),
            "{rows}: one each"
        );
    }
}

#[test]
fn where_projects_dont_fit_home_follows_whats_picked() {
    let v = crowd(&State::Working);
    let shows = |i: usize| {
        let picked = Row::Agent(format!("fox-{i}"));
        let page = home(&v, &picked, false, &standing(FULL), (89, 33));
        let buf = drawn(&page.lines, 89, 33);
        assert!(row_of(&buf, "more").is_some(), "it says there are more");
        row_of(&buf, &format!("openherd.ai/p/p-{i} ")).is_some()
    };
    assert!((0..40).all(shows));
}

#[test]
fn everyone_who_needs_the_person_is_named_in_the_box() {
    let mut v = several();
    let one = row_of(&home_on(&v, 89, 33), "for the others");
    assert_eq!(one, None, "one alone has the box");
    v.agents[0].state = State::OutOfUsage(None);
    let page = page(&v, 89, 33);
    let boxed: String = page.lines[page.key.clone()]
        .iter()
        .map(Line::to_string)
        .collect();
    assert!(boxed.contains("@brave-fox-91") && boxed.contains("@quick-cocoa-96"));
    // What Enter opens is the one that asks: that's the one the person can help.
    assert_eq!(target(&v, &Row::Home).unwrap().name, "quick-cocoa-96");
    let many = home_on(&crowd(&State::Asking("OK".into())), 89, 33);
    assert!(rows_with(&many, "asks you something") < 5, "a few of many");
}

#[test]
fn an_agent_out_of_usage_does_not_need_its_person() {
    let mut v = several();
    for a in v.agents.iter_mut().filter(|a| a.state.here()) {
        a.state = State::OutOfUsage(None);
    }
    let buf = home_on(&v, 89, 33);
    assert!(row_of(&buf, "● 3 out of usage").is_some());
    assert_eq!(
        rows_with(&buf, "need you") + rows_with(&buf, "needs you"),
        0
    );
}

#[test]
fn what_isnt_known_yet_isnt_said_to_be_nothing() {
    let mut v = busy(State::Waiting);
    let under = |v: &Now| {
        let buf = home_on(v, 80, 30);
        row(&buf, row_of(&buf, "Latest in").unwrap() + 1)
    };
    v.projects[0].latest = Err("Looking…".into());
    let unknown = under(&v);
    v.projects[0].latest = Ok(Vec::new());
    assert_ne!(under(&v), unknown);
}

#[test]
fn words_from_elsewhere_cant_move_the_cursor() {
    let mut v = several();
    v.agents[0].doing = Some("a\x1b[2Jb\nc".into());
    v.projects[0].latest.as_mut().unwrap()[0].text = "\x07ring".into();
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

#[test]
fn every_agent_here_is_counted_whatever_its_doing() {
    let mut v = several();
    for state in [
        State::Working,
        State::Waiting,
        State::Starting,
        State::Stopped,
        State::Leaving,
        State::Asking("OK".into()),
        State::OutOfUsage(None),
    ] {
        v.agents[1].state = state;
        let buf = home_on(&v, 89, 33);
        // Beside the sheep, a line for each state: its dot, how many, and its words.
        let lines = (0..10).map(|y| row(&buf, y));
        let counts = lines.filter_map(|l| l.split(['●', '○']).nth(1).map(str::to_string));
        let of = |l: String| l.split_whitespace().next()?.parse::<usize>().ok();
        assert_eq!(counts.filter_map(of).sum::<usize>(), 3);
    }
}

#[test]
fn messages_end_where_the_box_does() {
    let mut v = several();
    let long = "Merged, and now a long story about it. ".repeat(9);
    v.projects[0].latest = Ok(vec![said("1m", "@tidy-owl-8", &long)]);
    v.agents[0].doing = Some(long);
    for cols in [60, 89, 149, 202] {
        for v in [&v, &busy(State::Waiting)] {
            let buf = home_on(v, cols, 40);
            let last = |y| (0..cols).rev().find(|&x| buf[(x, y)].symbol() != " ");
            let key = row_of(&buf, "╭").unwrap();
            let edge = last(key).unwrap();
            let ends: Vec<_> = (key..40).filter_map(last).collect();
            assert!(ends.iter().all(|x| *x <= edge), "{cols}: {ends:?}");
        }
        let buf = home_on(&v, cols, 40);
        let cut = |y: &u16| row(&buf, *y).trim_end().ends_with('…');
        assert_eq!((0..40).filter(cut).count(), 2, "{cols}");
    }
}
