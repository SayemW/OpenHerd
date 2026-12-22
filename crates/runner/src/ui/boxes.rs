//! Boxes: around the key to press next, and around a question.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::look::{AMBER, TAB_INK, clip, paint, spans};

/// What a box takes of a row: its side and two spaces, on the left and on the right.
pub(crate) const SIDES: usize = 6;

/// `lines` in an amber box `cols` wide.
pub(crate) fn boxed(lines: &[Line<'static>], cols: usize) -> Vec<Line<'static>> {
    let inside = cols.saturating_sub(SIDES);
    let edge = |left: &str, right: &str| {
        let across = "─".repeat(inside + SIDES - 2);
        Line::from(paint(format!("{left}{across}{right}"), AMBER))
    };
    let mut out = vec![edge("╭", "╮")];
    out.extend(lines.iter().map(|line| {
        let line = clip(line, inside);
        let pad = " ".repeat(inside.saturating_sub(line.width()));
        std::iter::once(paint("│  ", AMBER))
            .chain(spans(&line))
            .chain([Span::raw(pad), paint("  │", AMBER)])
            .collect()
    }));
    out.push(edge("╰", "╯"));
    out
}

/// A key to press, drawn as a button.
pub(crate) fn button(key: &str) -> Span<'static> {
    let style = Style::new()
        .fg(TAB_INK)
        .bg(AMBER)
        .add_modifier(Modifier::BOLD);
    Span::styled(format!(" {key} "), style)
}
