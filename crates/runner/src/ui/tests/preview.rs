//! Pictures of the look, for a person to check: the window, its Home, a question, the banner and the
//! checklist, written to `target/ui-preview/`. Each as `.txt` (the characters)
//! and `.ans` (with colors: `cat` it in a terminal). Run with
//! `cargo test -p openherd-runner preview -- --ignored`.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use ratatui::text::{Line, Span};

use super::window::Shown;
use super::{BARE, FULL, NEAREST, agent, busy, drawn, on, project, row, said, several};
use crate::ui::colors::Look;
use crate::ui::list::{Entry, Row, narrow, wide};
use crate::ui::look::{AMBER, LINK, clip, paint, strong};
use crate::ui::page::home;
use crate::ui::pick::Ask;
use crate::ui::sheep::{Graze, standing};
use crate::ui::{Now, State};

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

#[test]
#[ignore = "writes pictures to target/ui-preview for a person to look at"]
fn preview() {
    for at in LOOKS {
        grazes(at);
        homes(at);
        windows(at);
        lists(at);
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

/// Home, in each state it has: alone, just added, and with others.
fn homes(at: (&str, Look)) {
    let mut graze = Graze::new(at.1);
    let still = graze.next(false);
    let grazing = (0..8).map(|_| graze.next(true)).last().unwrap();
    let shot = |name: &str, v: &Now, added: bool, size: (u16, u16)| {
        let works = v.agents.iter().any(|a| a.state == State::Working);
        let sheep = if works { &grazing } else { &still };
        let page = home(v, &Row::Home, added, sheep, size);
        screen(at, name, &page.lines, size);
    };
    shot("home-added", &busy(State::Working), true, (89, 33));
    shot("home-waiting", &busy(State::Waiting), false, (80, 23));
    shot("home-several", &several(), false, (89, 33));
    let resets = "\"Resets Dec 22 at 8:04 AM\"".to_string();
    shot(
        "home-out-of-usage",
        &busy(State::OutOfUsage(Some(resets))),
        false,
        (89, 33),
    );
    let asking = State::Asking("Do you want to proceed".into());
    shot("home-asking", &busy(asking), false, (59, 23));
    let mut stopped = busy(State::Stopped);
    stopped.projects[0].latest = Some(Vec::new());
    shot("home-stopped-nothing-yet", &stopped, false, (72, 20));
}

/// The whole window: a few agents, many, one, and a small window.
fn windows(at: (&str, Look)) {
    let shot = |name: &str, v: Now, size: (u16, u16)| {
        let buf = Shown::on(v, size, at.1).see();
        let cell = |x, y| Span::styled(buf[(x, y)].symbol().to_string(), buf[(x, y)].style());
        let line = |y| (0..size.0).map(|x| cell(x, y)).collect::<Line<'static>>();
        let lines: Vec<String> = (0..size.1).map(|y| FULL.ansi(&line(y))).collect();
        let file = folder(at.0).join(format!("{name}.ans"));
        fs::write(file, lines.join("\n") + "\n").unwrap();
    };
    shot("window-several", several(), (120, 34));
    shot("window-many", many(), (120, 34));
    shot("window-alone", busy(State::Working), (120, 34));
    shot("window-small", several(), (80, 24));
}

/// An agent in each of six projects, three of which need their person.
fn many() -> Now {
    let asks = || State::Asking("OK".into());
    let out = State::OutOfUsage(Some("\"Resets 3pm\"".into()));
    let all = [
        ("stock-app", "happy-finch-82", asks()),
        ("trail-maps", "calm-birch-07", asks()),
        ("bird-atlas", "lucky-pine-40", out),
        ("tiny-synth", "plum-hare-23", State::Working),
        ("recipe-box", "warm-kiwi-61", State::Waiting),
        ("moon-notes", "brave-fox-91", State::Working),
    ];
    let say = |who: &str| {
        vec![
            said("2m", "@swift-fox-9", "I'll take the sorting next."),
            said("6m", &format!("@{who}"), "Tests pass, so it's ready."),
        ]
    };
    Now {
        projects: all.iter().map(|(p, who, _)| project(p, say(who))).collect(),
        agents: all
            .into_iter()
            .map(|(p, who, state)| agent(who, "Codex", p, state))
            .collect(),
    }
}

/// The lists: on the left, and across a small window. And a question, as pickers show it.
fn lists(at: (&str, Look)) {
    let picked = Row::Agent("cosy-sprout-66".into());
    let lines = |list: Vec<Entry>| list.into_iter().map(|e| e.line).collect::<Vec<_>>();
    screen(
        at,
        "list",
        &lines(narrow(&several(), &picked, 33)),
        (30, 33),
    );
    screen(
        at,
        "list-wide",
        &lines(wide(&several(), &picked, 80)),
        (80, 20),
    );
    let mut pick = Ask::new("Which project?", &["tidepool".into(), "maps".into()]);
    pick.hint = "↑↓ choose · Enter · Esc quits".into();
    screen(at, "question", &pick.lines(1), (80, 12));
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
