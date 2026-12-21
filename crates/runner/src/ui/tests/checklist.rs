//! The checklist: a spinner while a step runs, then ✓ or ✗; lines said meanwhile; holding it
//! while the person is asked something; plain lines with no terminal.

use std::thread::sleep;
use std::time::{Duration, Instant};

use ratatui::text::Line;

use super::Printed;
use crate::ui::look::{Look, strong};
use crate::ui::steps::{Checklist, took, turning};

/// A checklist on a terminal, printing to `out`.
fn live(out: &Printed) -> Checklist {
    Checklist::new(Box::new(out.clone()), true, Look::Plain)
}

/// Long enough for the spinner to draw a few frames.
const A_FEW: Duration = Duration::from_millis(300);

/// How many spinner frames are in `text`.
fn frames(text: &str) -> usize {
    text.matches('\r').count()
}

/// Whether `drawn` comes true within a few seconds: a busy machine (a CI Mac running every test
/// at once) may draw the spinner's frames later than `A_FEW`.
fn soon(drawn: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while !drawn() {
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn a_step_spins_then_ends_in_a_tick() {
    let out = Printed::default();
    let list = live(&out);
    let step = list.step("Joining x");
    assert!(soon(|| frames(&out.text()) >= 2), "{:?}", out.text());
    let spinning = out.text();
    assert!(
        spinning.starts_with("\r  ⠋ Joining x…\x1b[K"),
        "{spinning:?}"
    );
    step.done_as("Joined x");
    let ended = out.text();
    assert!(ended.ends_with("\r\x1b[K  ✓ Joined x\n"), "{ended:?}");
    sleep(A_FEW);
    assert_eq!(out.text(), ended, "the spinner stopped");
}

#[test]
fn a_step_done_as_it_said_keeps_its_words() {
    let out = Printed::default();
    let list = live(&out);
    list.step("Docker is running").done();
    assert!(out.text().ends_with("  ✓ Docker is running\n"));
}

#[test]
fn a_step_dropped_without_being_done_ends_in_a_cross() {
    let out = Printed::default();
    let list = live(&out);
    {
        let _step = list.step("Checking Docker");
        assert!(soon(|| frames(&out.text()) >= 1), "it spins");
    }
    assert!(out.text().ends_with("\r\x1b[K  ✗ Checking Docker\n"));
}

#[test]
fn a_step_unsaid_leaves_no_line() {
    let out = Printed::default();
    let list = live(&out);
    let step = list.step("Linux");
    assert!(soon(|| frames(&out.text()) >= 1), "it spins");
    step.unsaid();
    assert!(out.text().ends_with("\r\x1b[K"), "{:?}", out.text());
    let plain = Printed::default();
    Checklist::new(Box::new(plain.clone()), false, Look::Plain)
        .step("Linux")
        .unsaid();
    assert_eq!(plain.text(), "", "nor where there's no terminal");
}

#[test]
fn a_step_within_another_shows_until_it_ends() {
    let out = Printed::default();
    let list = live(&out);
    let outer = list.step("Leaving");
    let inner = list.step("Finishing its step");
    assert!(soon(|| out.text().contains(" Finishing its step…")));
    inner.unsaid();
    let so_far = out.text().len();
    assert!(soon(|| out.text()[so_far..].contains(" Leaving…")), "again");
    outer.done_as("Left");
    assert!(out.text().ends_with("\r\x1b[K  ✓ Left\n"));
}

#[test]
fn a_slow_step_says_how_long_it_has_run() {
    let out = Printed::default();
    let list = live(&out);
    let step = list.step("Building");
    assert!(soon(|| out.text().contains("Building… 3s\x1b[K")), "slow");
    assert!(out.text().contains("Building…\x1b[K"), "not at first");
    step.done();
    let time = |s| took(Duration::from_secs(s));
    assert_eq!([time(59), time(60), time(125)], ["59s", "1m 0s", "2m 5s"]);
}

#[test]
fn the_marks_are_colored_where_colors_show() {
    let out = Printed::default();
    let list = Checklist::new(Box::new(out.clone()), true, Look::Full);
    list.step("a").done();
    let b = list.step("b");
    assert!(soon(|| out.text().contains(" b…")), "b spins");
    drop(b);
    let text = out.text();
    assert!(
        text.contains("\x1b[38;2;63;212;115m✓\x1b[0m a\n"),
        "{text:?}"
    );
    assert!(
        text.contains("\x1b[38;2;242;63;67m✗\x1b[0m b\n"),
        "{text:?}"
    );
    assert!(text.contains("\x1b[38;2;255;181;71m⠋\x1b[0m"), "{text:?}");
}

#[test]
fn a_line_said_meanwhile_clears_the_spinner_first() {
    let out = Printed::default();
    let list = live(&out);
    let step = list.step("Building");
    assert!(soon(|| frames(&out.text()) >= 1), "it spins");
    list.say("The first time takes a few minutes…");
    let said = out.text();
    assert!(said.ends_with("\r\x1b[KThe first time takes a few minutes…\n"));
    assert!(
        soon(|| frames(&out.text()[said.len()..]) >= 2),
        "it spins again, under"
    );
    step.done();
}

#[test]
fn holding_stops_the_spinner_and_leaves_the_step_with_a_dot() {
    let out = Printed::default();
    let list = live(&out);
    let step = list.step("Checking GitHub");
    assert!(soon(|| frames(&out.text()) >= 1), "it spins");
    let during = list.hold(|| {
        let before = out.text();
        assert!(
            before.ends_with("\r\x1b[K  · Checking GitHub\n"),
            "{before:?}"
        );
        // Asked twice over (a question inside a sign-in): the dot isn't repeated.
        list.hold(|| sleep(A_FEW));
        out.text()[before.len()..].to_string()
    });
    assert_eq!(during, "", "nothing drawn while held");
    let after = out.text();
    assert!(
        soon(|| frames(&out.text()[after.len()..]) >= 2),
        "it spins again"
    );
    step.done_as("GitHub is signed in");
}

#[test]
fn steps_inside_steps_each_end_on_their_own_line() {
    let out = Printed::default();
    let list = live(&out);
    let outer = list.step("Outer");
    let inner = list.step("Inner");
    sleep(Duration::from_millis(100));
    inner.done();
    let mid = out.text();
    assert!(
        soon(|| out.text()[mid.len()..].contains("Outer…")),
        "the outer spins again"
    );
    outer.done();
    assert!(out.text().ends_with("  ✓ Outer\n"));
}

#[test]
fn with_no_terminal_it_prints_plain_lines() {
    let out = Printed::default();
    let list = Checklist::new(Box::new(out.clone()), false, Look::Plain);
    let step = list.step("Checking Docker");
    sleep(Duration::from_millis(200));
    assert_eq!(out.text(), "", "no spinner");
    step.done_as("Docker is running");
    list.say("a line");
    // A step that stops the run says nothing; the error does.
    drop(list.step("Joining x"));
    list.hold(|| ());
    assert_eq!(out.text(), "  ✓ Docker is running\na line\n");
}

#[test]
fn the_banner_shows_the_sheep_beside_its_lines_on_a_terminal_only() {
    let lines = [
        Line::default(),
        Line::from(strong("OpenHerd")),
        Line::raw("as @x  "),
    ];
    let out = Printed::default();
    Checklist::new(Box::new(out.clone()), true, Look::Plain).banner(&lines);
    let shown: Vec<String> = out.text().lines().map(str::to_string).collect();
    assert_eq!(shown.len(), 8);
    assert!(shown.iter().any(|l| l.contains('▄')));
    let at = shown[1].find("OpenHerd").unwrap();
    assert_eq!(shown[1][..at].chars().count(), 16 + 3, "beside the sheep");
    let out = Printed::default();
    Checklist::new(Box::new(out.clone()), false, Look::Plain).banner(&lines);
    assert_eq!(out.text(), "\nOpenHerd\nas @x\n");
}

#[test]
fn an_agents_lines_are_quoted_to_fit() {
    let word = "x".repeat(120);
    let sentence = format!("{} and the end", "word ".repeat(18).trim_end());
    let quoted = super::super::quote_to(["short  ", &word, &sentence], 100);
    let lines: Vec<&str> = quoted.lines().collect();
    assert!(lines.iter().all(|l| l.starts_with("  │ ")), "{quoted}");
    assert!(
        lines.iter().all(|l| l.chars().count() <= 4 + 100),
        "{quoted}"
    );
    assert_eq!(lines[0], "  │ short");
    assert_eq!(lines[1].chars().count(), 4 + 100, "a word too long is cut");
    assert_eq!(
        lines[2],
        format!("  │   {}", "x".repeat(20)),
        "going on two in"
    );
    let words: Vec<&str> = lines[3..]
        .iter()
        .map(|l| l.trim_start_matches("  │ ").trim_start())
        .collect();
    assert_eq!(
        words.join(" "),
        sentence,
        "it wraps between words, losing none"
    );
    let rule = "─".repeat(120);
    let quoted = super::super::quote_to([rule.as_str()], 100);
    assert_eq!(
        quoted,
        format!("  │ {}", "─".repeat(100)),
        "a rule is cut, not wrapped"
    );
}

/// A line wider than the terminal would wrap, and leave a copy behind at every tick.
#[test]
fn the_spinners_line_fits_the_terminal() {
    let text = "Removing what older builds of the box left in Docker";
    let at = |secs, cols| turning(text, 0, Duration::from_secs(secs), cols);
    assert_eq!(at(10, 80).to_string(), format!("  ⠋ {text}… 10s"));
    for cols in [12, 37, 60, 61] {
        for secs in [0, 9, 10, 75] {
            let line = at(secs, cols);
            assert!(line.width() < cols, "{cols} columns: {line}");
            assert!(line.to_string().contains('…'), "{line}");
        }
    }
    assert!(at(10, 60).to_string().ends_with("… 10s"), "the time stays");
}
