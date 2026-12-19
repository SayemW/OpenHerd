//! Home's foot, just above the tabs: what closing the window does, and the key that opens the
//! agent's app, in a box across the window. It's always in the same place, and the last thing
//! read, so a person who watches finds how to work with their agent.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::look::{AMBER, MUTED, TAB_INK, clip, paint, strong};
use super::page::{indented, plain};
use super::{Now, State};

/// The key, drawn as a button. Enter, not F2: on a Mac laptop F2 needs fn.
const KEY: &str = " Press Enter ";
/// From how many rows above the tabs the key has its box, and the foot says what closing does:
/// below that, the rows are for the agent's name and state.
const ROOM_FOR_BOX: usize = 10;
const ROOM_FOR_NOTE: usize = 18;
/// What the box takes of a row: a space, its side and two spaces, on the left and on the right.
const SIDES: usize = 8;

/// The foot for a window `cols` wide with `rows` above the tabs, and how many of its last lines
/// are the key's: a click there opens the app too.
pub(crate) fn foot(v: &Now, cols: u16, rows: usize) -> (Vec<Line<'static>>, usize) {
    let cols = usize::from(cols);
    let mut lines = if rows < ROOM_FOR_NOTE {
        Vec::new()
    } else {
        note(cols)
    };
    let Some((button, more)) = opens(v) else {
        return (lines, 0);
    };
    let key = if rows < ROOM_FOR_BOX {
        vec![indented(button)]
    } else {
        let more = more.map(|more| {
            let under = Span::raw(" ".repeat(KEY.len() + 2));
            Line::from(vec![under, paint(more.to_string(), MUTED)])
        });
        let inside: Vec<Line<'static>> = std::iter::once(Line::from(button)).chain(more).collect();
        boxed(&inside, cols)
    };
    let keys = key.len();
    lines.extend(key);
    (lines, keys)
}

/// What closing the window does, on a line, or two in a narrow window.
fn note(cols: usize) -> Vec<Line<'static>> {
    let said = [
        "Keep this window open.",
        "If you close it, your agent leaves the project.",
    ];
    let whole = said.join(" ");
    let mut lines = vec![Line::default()];
    if whole.len() + 2 <= cols {
        lines.push(indented([paint(whole, MUTED)]));
    } else {
        lines.extend(said.map(|s| indented([paint(s.to_string(), MUTED)])));
    }
    lines
}

/// The key and what it's for, and more about that; None when there's no app to open yet.
fn opens(v: &Now) -> Option<(Vec<Span<'static>>, Option<&'static str>)> {
    let cli = plain(&v.cli);
    let (what, more) = match &v.state {
        State::Working(_) | State::Waiting(_) => (
            format!("Work with your agent in {cli}"),
            Some("Give it a task, or watch it work."),
        ),
        State::Asking(_) => (format!("Answer {cli}"), None),
        State::OutOfUsage(_) => (format!("Open {cli}"), None),
        State::Stopped => (format!("Start {cli} again"), None),
        State::Starting | State::Moved | State::Left => return None,
    };
    let button = Style::new()
        .fg(TAB_INK)
        .bg(AMBER)
        .add_modifier(Modifier::BOLD);
    Some((
        vec![Span::styled(KEY, button), Span::raw("  "), strong(what)],
        more,
    ))
}

/// `lines` in a box across a window `cols` wide.
fn boxed(lines: &[Line<'static>], cols: usize) -> Vec<Line<'static>> {
    let inside = cols.saturating_sub(SIDES);
    let edge = |left: &str, right: &str| {
        let across = "─".repeat(inside + 4);
        Line::from(paint(format!(" {left}{across}{right}"), AMBER))
    };
    let mut all = vec![edge("╭", "╮")];
    all.extend(lines.iter().map(|line| {
        let line = clip(line, inside);
        let pad = " ".repeat(inside - line.width());
        std::iter::once(paint(" │  ", AMBER))
            .chain(line.spans)
            .chain([Span::raw(pad), paint("  │", AMBER)])
            .collect()
    }));
    all.push(edge("╰", "╯"));
    all
}
