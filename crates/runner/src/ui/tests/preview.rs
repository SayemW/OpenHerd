//! Pictures of the look, for a person to check: Home, the stop question, the list of agents, the
//! banner and the checklist, written to `target/ui-preview/`. Each as `.txt` (the characters)
//! and `.ans` (with colors: `cat` it in a terminal). Run with
//! `cargo test -p openherd-runner preview -- --ignored`.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use ratatui::text::{Line, Span};

use super::{BARE, FULL, NEAREST, busy, drawn, on, row};
use crate::ui::colors::Look;
use crate::ui::home::home_view;
use crate::ui::look::{AMBER, LINK, beside, clip, paint, strong};
use crate::ui::pick::Ask;
use crate::ui::sheep::{Graze, standing};
use crate::ui::{Now, Said, State};

/// The terminals the pictures are for, and their folders.
const LOOKS: [(&str, Look); 6] = [
    ("dark", FULL),
    (
        "light",
        Look {
            light: true,
            ..FULL
        },
    ),
    ("dark-256", NEAREST),
    (
        "light-256",
        Look {
            light: true,
            ..NEAREST
        },
    ),
    ("no-color", BARE),
    (
        "no-color-light",
        Look {
            light: true,
            ..BARE
        },
    ),
];

/// Where the pictures for a terminal go.
fn folder(terminal: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    let dir = target.join("ui-preview").join(terminal);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A full screen of `lines`, `cols` by `rows`, as `name.txt` and `name.ans`.
fn screen((terminal, look): (&str, Look), name: &str, lines: &[Line<'static>], size: (u16, u16)) {
    let (cols, rows) = size;
    let buf = drawn(lines, cols, rows);
    let text: Vec<String> = (0..rows)
        .map(|y| row(&buf, y).trim_end().to_string())
        .collect();
    let ansi: Vec<String> = lines
        .iter()
        .map(|l| look.ansi(&clip(l, usize::from(cols))))
        .collect();
    let dir = folder(terminal);
    fs::write(dir.join(format!("{name}.txt")), text.join("\n") + "\n").unwrap();
    fs::write(dir.join(format!("{name}.ans")), ansi.join("\n") + "\n").unwrap();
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
    for at in LOOKS {
        grazes(at);
        homes(at);
        questions(at);
        checklist(at);
    }
}

/// The sheep standing, and at four moments of a graze.
fn grazes(at: (&str, Look)) {
    let mut graze = Graze::new(at.1);
    let moments: Vec<_> = (0..27).map(|_| graze.next(true)).collect();
    let mut row = standing(at.1);
    for t in [2, 5, 6, 8] {
        row = side_by_side(&row, &moments[t]);
    }
    screen(at, "sheep-grazing", &row, (100, 8));
}

/// Two pictures, the second to the right of the first.
fn side_by_side(left: &[Line<'static>], right: &[Line<'static>]) -> Vec<Line<'static>> {
    let gap = || std::iter::once(Span::raw("   "));
    let row = |(l, r): (&Line<'static>, &Line<'static>)| {
        l.iter()
            .cloned()
            .chain(gap())
            .chain(r.iter().cloned())
            .collect()
    };
    left.iter().zip(right).map(row).collect()
}

/// Home, in each state it has.
fn homes(at: (&str, Look)) {
    let mut graze = Graze::new(at.1);
    let still = graze.next(false);
    let grazing = (0..8).map(|_| graze.next(true)).last().unwrap();
    let shot = |name: &str, v: &Now, size: (u16, u16)| {
        let working = matches!(v.state, State::Working(_));
        let sheep = if working { &grazing } else { &still };
        let (lines, _) = home_view(v, sheep, size.0, size.1);
        screen(at, name, &lines, size);
    };
    let mut waiting = busy(State::Waiting(Some("waiting since 2m".into())));
    shot("home-waiting", &waiting, (80, 24));
    shot("home-busy-thread", &busy_thread(), (80, 26));
    let working = busy(State::Working(Some("Reviewing PR #64 (stdin)".into())));
    shot("home-working", &working, (100, 30));

    let resets = "\"Resets Dec 22 at 8:04 AM\"".to_string();
    let mut spent = busy(State::OutOfUsage(Some(resets)));
    spent.cli = "Antigravity".into();
    shot("home-out-of-usage-wide", &spent, (100, 30));
    shot("home-out-of-usage", &spent, (80, 24));

    waiting.state = State::Asking("Do you want to proceed".into());
    waiting.others.clear();
    shot("home-asking", &waiting, (59, 20));
    waiting.state = State::Stopped;
    waiting.latest = Vec::<Said>::new();
    shot("home-stopped-nothing-yet", &waiting, (72, 20));
}

/// The questions: whether to stop, and which agent to open.
fn questions(at: (&str, Look)) {
    let stop = Ask::new(
        "Stop @brave-fox-91?\nIt finishes its current step, may post a last message\nand leaves herd-e2e-test.",
        &["Stop and leave".into(), "Keep working".into()],
    );
    screen(at, "stop-question", &stop.lines(0), (80, 24));

    let mut welcome = Ask::new("Pick one to open in this window.", &[]);
    welcome.above = beside(
        &standing(at.1),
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
    screen(at, "welcome", &welcome.lines(1), (90, 24));
}

/// The checklist as `start` shows it: the banner, steps done, a question held, one that fails.
fn checklist((terminal, look): (&str, Look)) {
    let (list, screen) = on(80, look);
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
    let spinning = screen.text();
    step.done_as("Joined herd-e2e-test");
    drop(list.step("Starting Claude Code"));
    let dir = folder(terminal);
    fs::write(dir.join("checklist.ans"), screen.formatted()).unwrap();
    fs::write(dir.join("checklist.txt"), screen.text()).unwrap();
    fs::write(dir.join("checklist-spinning.txt"), spinning).unwrap();
}
