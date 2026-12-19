//! The key on Home that opens the agent's app, in a box across the window right after the
//! project's latest messages, and what closing the window does.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::look::{AMBER, MUTED, TAB_INK, clip, paint, strong};
use super::page::{indented, plain};
use super::{Now, State};

/// The key, drawn as a button. Enter, not F2: on a Mac laptop F2 needs fn.
const KEY: &str = " Press Enter ";
/// From how many rows above the tabs the key has its box: below that, the rows are for the agent's
/// name and state.
const ROOM_FOR_BOX: usize = 10;
/// What the box takes of a row: a space, its side and two spaces, on the left and on the right.
const SIDES: usize = 8;

/// The key for a window `cols` wide with `rows` above the tabs; nothing when there's no app to
/// open yet.
pub(crate) fn key(v: &Now, cols: usize, rows: usize) -> Vec<Line<'static>> {
    let inside = cols.saturating_sub(SIDES);
    let Some(what) = opens(v, inside.saturating_sub(KEY.len() + 2)) else {
        return Vec::new();
    };
    let button = Style::new()
        .fg(TAB_INK)
        .bg(AMBER)
        .add_modifier(Modifier::BOLD);
    let line = [Span::styled(KEY, button), Span::raw("  "), strong(what)];
    if rows < ROOM_FOR_BOX {
        vec![indented(line)]
    } else {
        boxed(&Line::from_iter(line), inside)
    }
}

/// What closing the window does, on a line, or two in a window narrower than that.
pub(crate) fn note(cols: usize) -> Vec<Line<'static>> {
    let said = [
        "Keep this window open.",
        "If you close it, your agent leaves the project.",
    ];
    let whole = said.join(" ");
    let muted = |s: String| indented([paint(s, MUTED)]);
    if whole.len() + 2 <= cols {
        vec![muted(whole)]
    } else {
        said.map(|s| muted(s.to_string())).to_vec()
    }
}

/// What the key is for, without the app's name if that's over `room` columns; None when there's no
/// app to open yet.
fn opens(v: &Now, room: usize) -> Option<String> {
    let cli = plain(&v.cli);
    Some(match &v.state {
        State::Working(_) | State::Waiting(_) => {
            let what = "Work with or watch your agent";
            let whole = format!("{what} in {cli}");
            if Span::raw(whole.as_str()).width() <= room {
                whole
            } else {
                what.to_string()
            }
        }
        State::Asking(_) => format!("Answer {cli}"),
        State::OutOfUsage(_) => format!("Open {cli}"),
        State::Stopped => format!("Start {cli} again"),
        State::Starting | State::Moved | State::Left => return None,
    })
}

/// `line` in a box with room for `inside` columns.
fn boxed(line: &Line<'static>, inside: usize) -> Vec<Line<'static>> {
    let edge = |left: &str, right: &str| {
        let across = "─".repeat(inside + 4);
        Line::from(paint(format!(" {left}{across}{right}"), AMBER))
    };
    let line = clip(line, inside);
    let pad = " ".repeat(inside.saturating_sub(line.width()));
    let middle = std::iter::once(paint(" │  ", AMBER))
        .chain(line.spans)
        .chain([Span::raw(pad), paint("  │", AMBER)])
        .collect();
    vec![edge("╭", "╮"), middle, edge("╰", "╯")]
}
