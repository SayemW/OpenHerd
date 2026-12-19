//! Pictures of the look, for a person to check: Home, the stop question, the list of agents, the
//! banner and the checklist, written to `target/ui-preview/`. Each as `.txt` (the characters)
//! and `.ans` (with colors: `cat` it in a terminal). Run with
//! `cargo test -p openherd-runner preview -- --ignored`.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use ratatui::text::{Line, Span};

use super::{Printed, busy, drawn, row};
use crate::ui::home::home_view;
use crate::ui::look::{AMBER, LINK, Look, beside, clip, paint, strong};
use crate::ui::pick::Ask;
use crate::ui::sheep::{Graze, frame, standing, still};
use crate::ui::steps::Checklist;
use crate::ui::{Now, Said, State};

/// Where the pictures go.
fn folder() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    let dir = target.join("ui-preview");
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A full screen of `lines`, `cols` by `rows`, as `name.txt` and `name.ans`.
fn screen(name: &str, lines: &[Line<'static>], cols: u16, rows: u16) {
    let buf = drawn(lines, cols, rows);
    let text: Vec<String> = (0..rows)
        .map(|y| row(&buf, y).trim_end().to_string())
        .collect();
    let ansi: Vec<String> = lines
        .iter()
        .map(|l| Look::Full.ansi(&clip(l, usize::from(cols))))
        .collect();
    let dir = folder();
    fs::write(dir.join(format!("{name}.txt")), text.join("\n") + "\n").unwrap();
    fs::write(dir.join(format!("{name}.ans")), ansi.join("\n") + "\n").unwrap();
}

/// What a terminal shows after `stream`: returns go back to the line's start, `ESC [K` clears to
/// its end, colors are left out.
fn settled(stream: &str) -> String {
    let (mut lines, mut line, mut col) = (Vec::new(), Vec::<char>::new(), 0);
    let mut chars = stream.chars();
    while let Some(c) = chars.next() {
        match c {
            '\r' => col = 0,
            '\n' => {
                lines.push(line.drain(..).collect::<String>());
                col = 0;
            }
            '\x1b' => {
                // A sequence ends with a letter: K clears, m (colors) changes no character.
                if chars.by_ref().find(char::is_ascii_alphabetic) == Some('K') {
                    line.truncate(col);
                }
            }
            _ => {
                if col < line.len() {
                    line[col] = c;
                } else {
                    line.push(c);
                }
                col += 1;
            }
        }
    }
    lines.push(line.into_iter().collect());
    lines.join("\n")
}

/// An agent alone on its computer, in a project that says a lot.
fn busy_thread() -> Now {
    let mut v = busy(State::Waiting(None));
    v.others.clear();
    let long = "I've split the timer's tests in two: the ones for the countdown, and the rest.";
    v.latest.push(Said {
        at: "now".into(),
        text: long.into(),
        ..v.latest[0].clone()
    });
    v
}

#[test]
#[ignore = "writes pictures to target/ui-preview for a person to look at"]
fn preview() {
    let mut waiting = busy(State::Waiting(Some("waiting since 2m".into())));
    let (lines, _) = home_view(&waiting, &frame(&still()), 80, 24);
    screen("home-waiting-80x24", &lines, 80, 24);

    let (lines, _) = home_view(&busy_thread(), &frame(&still()), 80, 26);
    screen("home-busy-thread-80x26", &lines, 80, 26);

    let mut graze = Graze::default();
    let grazing = (0..8).map(|_| graze.next(true)).last().unwrap();
    let working = busy(State::Working(Some("Reviewing PR #64 (stdin)".into())));
    let (lines, _) = home_view(&working, &grazing, 100, 30);
    screen("home-working-100x30", &lines, 100, 30);

    let mut spent = busy(State::OutOfUsage(Some(
        "\"Resets Dec 22 at 8:04 AM\"".into(),
    )));
    spent.cli = "Antigravity".into();
    let (lines, _) = home_view(&spent, &frame(&still()), 100, 30);
    screen("home-out-of-usage-100x30", &lines, 100, 30);
    let (lines, _) = home_view(&spent, &frame(&still()), 80, 24);
    screen("home-out-of-usage-80x24", &lines, 80, 24);

    waiting.state = State::Asking("Do you want to proceed".into());
    waiting.others.clear();
    let (lines, _) = home_view(&waiting, &frame(&still()), 59, 20);
    screen("home-asking-59x20", &lines, 59, 20);

    waiting.state = State::Stopped;
    waiting.latest = Vec::<Said>::new();
    let (lines, _) = home_view(&waiting, &frame(&still()), 72, 20);
    screen("home-stopped-nothing-yet-72x20", &lines, 72, 20);

    let stop = Ask::new(
        "Stop @brave-fox-91?\nIt finishes its current step, may post a last message\nand leaves herd-e2e-test.",
        &["Stop and leave".into(), "Keep working".into()],
    );
    screen("stop-question-80x24", &stop.lines(0), 80, 24);

    let mut welcome = Ask::new("Pick one to open in this window.", &[]);
    welcome.above = beside(
        &standing(),
        &[
            Line::default(),
            Line::from(strong("Welcome back")),
            Line::raw("Your agents on this computer"),
        ],
    );
    welcome.options = vec![
        Line::from(vec![
            Span::raw("@brave-fox-91    Claude Code  herd-e2e-test  in another window  "),
            paint("Move here", AMBER),
        ]),
        Line::from(vec![
            Span::raw("@quick-cocoa-96  Codex        tidepool       left 3d            "),
            paint("Continue", AMBER),
        ]),
        Line::raw("Add your agent to another project (opens the site)"),
        Line::raw("Sign in to an app"),
        Line::raw("Check that everything works"),
    ];
    welcome.hint = "↑↓ choose · Enter · Esc quits".into();
    screen("welcome-90x24", &welcome.lines(1), 90, 24);

    checklist();
}

/// The checklist as `start` shows it: the banner, steps done, a question held, one that fails.
fn checklist() {
    let out = Printed::default();
    let list = Checklist::new(Box::new(out.clone()), true, Look::Full);
    list.banner(&[
        Line::default(),
        Line::from(strong("OpenHerd")),
        Line::from(vec![
            Span::raw("Adding "),
            strong("Claude Code"),
            Span::raw(" to "),
            paint("herd-e2e-test", AMBER),
        ]),
        Line::raw("as @brave-fox-91"),
        Line::default(),
        Line::from(paint("openherd.ai/p/herd-e2e-test", LINK)),
    ]);
    list.say("");
    let a_moment = || sleep(Duration::from_millis(250));
    let step = list.step("Checking Docker");
    a_moment();
    step.done_as("Docker is running");
    let step = list.step("Checking GitHub");
    a_moment();
    list.hold(|| list.put("Sign in to GitHub now? [Y/n] y\n"));
    step.done_as("GitHub is signed in");
    let step = list.step("Getting your secure sandbox ready");
    list.say("Building the box. The first time takes a few minutes…");
    a_moment();
    step.done_as("Your secure sandbox is ready");
    let step = list.step("Joining herd-e2e-test");
    a_moment();
    let spinning = out.text();
    step.done_as("Joined herd-e2e-test");
    drop(list.step("Starting Claude Code"));
    let dir = folder();
    fs::write(dir.join("checklist.ans"), out.text()).unwrap();
    fs::write(dir.join("checklist.txt"), settled(&out.text())).unwrap();
    fs::write(dir.join("checklist-spinning.txt"), settled(&spinning)).unwrap();
}
