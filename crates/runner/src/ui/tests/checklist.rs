//! The checklist: a spinner while a step runs, then ✓ or ✗; lines said meanwhile; holding it
//! while the person is asked something; plain lines with no terminal.

use std::collections::HashSet;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use indicatif::ProgressDrawTarget;
use ratatui::text::Line;

use super::{FULL, PLAIN, Printed, Screen, on, soon};
use crate::ui::look::{marks, strong};
use crate::ui::sheep::{COLS, LINES};
use crate::ui::steps::{Checklist, took};
use crate::ui::wrap::{fit, quote_to};

/// A checklist on a terminal of the usual size.
fn live() -> (Checklist, Screen) {
    on(80, PLAIN)
}

/// Long enough for the spinner to draw a few frames.
const A_FEW: Duration = Duration::from_millis(300);

/// A line of the checklist that's done.
fn done(words: &str) -> String {
    format!("  {} {words}", marks().tick)
}

/// One that isn't.
fn failed(words: &str) -> String {
    format!("  {} {words}", marks().cross)
}

#[test]
fn a_step_spins_then_ends_in_a_tick() {
    let (list, screen) = live();
    let step = list.step("Joining x");
    // Any two of its frames: a slow machine skips some, and shows how long the step has taken.
    let mut seen: HashSet<&str> = HashSet::new();
    let moved = soon(|| {
        let text = screen.text();
        let shown = |frame: &&str| text.starts_with(&format!("  {frame} Joining x…"));
        seen.extend(marks().spinner.iter().copied().find(shown));
        seen.len() > 1
    });
    assert!(moved, "{:?}", screen.text());
    step.done_as("Joined x");
    assert_eq!(screen.text(), done("Joined x"));
    sleep(A_FEW);
    assert_eq!(screen.text(), done("Joined x"), "the spinner stopped");
    list.step("Docker is running").done();
    assert_eq!(
        screen.text(),
        format!("{}\n{}", done("Joined x"), done("Docker is running"))
    );
}

#[test]
fn a_step_dropped_without_being_done_ends_in_a_cross() {
    let (list, screen) = live();
    let step = list.step("Checking Docker");
    assert!(screen.shows("Checking Docker…"));
    drop(step);
    assert_eq!(screen.text(), failed("Checking Docker"));
}

#[test]
fn a_step_unsaid_leaves_no_line() {
    let (list, screen) = live();
    let step = list.step("Linux");
    assert!(screen.shows("Linux…"));
    step.unsaid();
    assert_eq!(screen.text(), "");
    let plain = Printed::default();
    Checklist::new(Box::new(plain.clone()), None, PLAIN)
        .step("Linux")
        .unsaid();
    assert_eq!(plain.text(), "", "nor where there's no terminal");
}

#[test]
fn a_step_within_another_shows_under_it_until_it_ends() {
    let (list, screen) = live();
    let outer = list.step("Leaving");
    let inner = list.step("Finishing its step");
    assert!(screen.shows("Leaving…") && screen.shows("Finishing its step…"));
    inner.done_as("Finished");
    assert!(soon(|| {
        let text = screen.text();
        text.starts_with(&done("Finished")) && text.ends_with("Leaving…")
    }));
    outer.done_as("Left");
    assert_eq!(
        screen.text(),
        format!("{}\n{}", done("Finished"), done("Left"))
    );
}

#[test]
fn a_slow_step_says_how_long_it_has_run() {
    let (list, screen) = live();
    let step = list.step("Building");
    assert!(
        soon(|| screen.text().ends_with("Building…")),
        "not at first"
    );
    assert!(screen.shows("Building… 3s"), "slow");
    step.done();
    let time = |s| took(Duration::from_secs(s));
    assert_eq!([time(59), time(60), time(125)], ["59s", "1m 0s", "2m 5s"]);
}

/// A line wider than the terminal wraps: it leaves no copy behind when it's drawn again.
#[test]
fn a_long_step_in_a_narrow_terminal_leaves_nothing_behind() {
    let (list, screen) = on(24, PLAIN);
    let step = list.step("Removing what older builds of the box left in Docker");
    assert!(soon(|| screen.text().contains("Removing")));
    sleep(A_FEW);
    assert_eq!(screen.text().matches("Removing").count(), 1);
    step.done_as("Removed");
    assert_eq!(screen.text(), done("Removed"));
}

#[test]
fn the_marks_are_colored_where_colors_show() {
    let (list, screen) = on(80, FULL);
    list.step("a").done();
    let b = list.step("b");
    assert!(screen.shows("b…"));
    let has = |color: &str, mark: &str| {
        let drawn = screen.formatted();
        assert!(drawn.contains(&format!("38;2;{color}m{mark}")), "{drawn:?}");
    };
    has("63;212;115", marks().tick);
    let frame = |text: &str| text.lines().last()?.trim().chars().next();
    let turning = frame(&screen.text()).unwrap().to_string();
    assert!(marks().spinner.contains(&turning.as_str()), "{turning}");
    drop(b);
    has("242;63;67", marks().cross);
}

#[test]
fn a_line_said_meanwhile_goes_above_the_spinner() {
    let (list, screen) = live();
    let step = list.step("Building");
    assert!(screen.shows("Building…"));
    list.say("The first time takes a few minutes…");
    assert!(soon(|| {
        let text = screen.text();
        text.starts_with("The first time takes a few minutes…\n") && text.ends_with("Building…")
    }));
    step.done_as("Built");
    assert_eq!(
        screen.text(),
        format!("The first time takes a few minutes…\n{}", done("Built"))
    );
}

#[test]
fn holding_stops_the_spinner_and_leaves_the_step_with_a_dot() {
    let (list, screen) = live();
    let step = list.step("Checking GitHub");
    assert!(screen.shows("Checking GitHub…"));
    list.hold(|| {
        assert_eq!(screen.text(), "  · Checking GitHub");
        list.put("Sign in? ");
        // Asked twice over (a question inside a sign-in): the dot isn't repeated.
        list.hold(|| sleep(A_FEW));
        assert_eq!(screen.text(), "  · Checking GitHub\nSign in?");
        sleep(A_FEW);
        assert_eq!(
            screen.text(),
            "  · Checking GitHub\nSign in?",
            "still held, after the inner one"
        );
        list.say("yes");
    });
    assert!(screen.shows("Checking GitHub…"), "it spins again");
    step.done_as("GitHub is signed in");
    assert_eq!(
        screen.text(),
        format!(
            "  · Checking GitHub\nSign in? yes\n{}",
            done("GitHub is signed in")
        )
    );
}

#[test]
fn with_no_terminal_it_prints_plain_lines() {
    let out = Printed::default();
    let list = Checklist::new(Box::new(out.clone()), None, PLAIN);
    let step = list.step("Checking Docker");
    sleep(Duration::from_millis(200));
    assert_eq!(out.text(), "", "no spinner");
    step.done_as("Docker is running");
    list.say("a line");
    // A step that stops the run says nothing; the error does.
    drop(list.step("Joining x"));
    list.hold(|| ());
    assert_eq!(
        out.text(),
        format!("{}\na line\n", done("Docker is running"))
    );
}

#[test]
fn the_banner_shows_the_sheep_beside_its_lines_on_a_terminal_only() {
    let lines = [
        Line::default(),
        Line::from(strong("OpenHerd")),
        Line::raw("as @x  "),
    ];
    let out = Printed::default();
    let hidden = Arc::new(ProgressDrawTarget::hidden);
    Checklist::new(Box::new(out.clone()), Some(hidden), PLAIN).banner(&lines);
    let shown: Vec<String> = out.text().lines().map(str::to_string).collect();
    assert_eq!(shown.len(), LINES);
    let at = shown[1].find("OpenHerd").unwrap();
    assert_eq!(shown[1][..at].chars().count(), COLS + 3, "beside the sheep");
    let out = Printed::default();
    Checklist::new(Box::new(out.clone()), None, PLAIN).banner(&lines);
    assert_eq!(out.text(), "\nOpenHerd\nas @x\n");
    let out = Printed::default();
    let hidden = Arc::new(ProgressDrawTarget::hidden);
    Checklist::new(Box::new(out.clone()), Some(hidden), FULL).banner(&lines);
    assert!(out.text().contains("\x1b[48;2;255;250;240m"), "its wool");
}

#[test]
fn an_agents_lines_are_quoted_to_fit() {
    let word = "x".repeat(120);
    let sentence = format!("{} and the end", "word ".repeat(18).trim_end());
    let quoted = quote_to(["short  ", &word, &sentence], 100);
    let lines: Vec<&str> = quoted.lines().collect();
    assert!(lines.iter().all(|l| l.starts_with("  │ ")), "{quoted}");
    assert!(
        lines.iter().all(|l| l.chars().count() <= 4 + 100),
        "{quoted}"
    );
    assert_eq!(lines[0], "  │ short");
    assert_eq!(lines[1].chars().count(), 4 + 100, "a word too long is cut");
    assert_eq!(lines[2], format!("  │ {}", "x".repeat(20)));
    let words: Vec<&str> = lines[3..]
        .iter()
        .map(|l| l.trim_start_matches("  │ "))
        .collect();
    assert_eq!(
        words.join(" "),
        sentence,
        "it breaks between words, losing none"
    );
    let rule = "─".repeat(120);
    let quoted = quote_to([rule.as_str(), "  ┃  ", "  ┃  Done"], 100);
    assert_eq!(quoted, "  │   ┃  Done", "a frame alone says nothing");
}

#[test]
fn a_line_too_long_is_broken_between_words() {
    let line = "  \x1b[32m✓\x1b[0m Your agent works, and openherd open brave-fox-91 shows it";
    assert_eq!(
        fit(line, 40),
        "  \x1b[32m✓\x1b[0m Your agent works, and openherd open\n    brave-fox-91 shows it",
        "its colors take no room, and it goes on under its words"
    );
    assert_eq!(fit("one two\n\nthree", 40), "one two\n\nthree");
    let address = format!("Open {}", "https://openherd.ai/p/a-b".repeat(2));
    assert_eq!(
        fit(&address, 52),
        address.replace(' ', "\n"),
        "a link stays whole"
    );
}
