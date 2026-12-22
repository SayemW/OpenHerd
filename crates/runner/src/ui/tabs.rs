//! The tabs at the bottom of an agent's window: OpenHerd, F1 Home, F2 its CLI, and Ctrl-C close
//! on the right. Each can be clicked.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::look::{AMBER, BAR, BAR_INK, INK, MUTED, TAB_INK};
use super::page::plain;
use super::screen::Key;

/// What a tab of the bar is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    /// Home, which is showing.
    Home,
    /// The agent's terminal.
    Watch,
    /// Closing the window, or stopping the agent (it asks which).
    Close,
}

/// What can be clicked, a tab or Home's key: where, in rows and columns from 0, and what for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    /// Its first and last row.
    pub(crate) rows: (usize, usize),
    /// Its first column.
    pub(crate) from: usize,
    /// Its last column.
    pub(crate) to: usize,
    /// What it's for: none for the name, OpenHerd.
    pub(crate) what: Option<Tab>,
}

/// The tabs on row `y`, `cols` wide, for an agent whose CLI is `cli`, and where each can be clicked.
pub(crate) fn bar(cli: &str, cols: u16, y: usize) -> (Line<'static>, Vec<Spot>) {
    let on_bar = Style::new().bg(BAR);
    let tabs = [
        (
            "OpenHerd".to_string(),
            None,
            on_bar.fg(INK).add_modifier(Modifier::BOLD),
        ),
        (
            "F1 Home".to_string(),
            Some(Tab::Home),
            Style::new()
                .fg(TAB_INK)
                .bg(AMBER)
                .add_modifier(Modifier::BOLD),
        ),
        (
            format!("F2 {}", plain(cli)),
            Some(Tab::Watch),
            on_bar.fg(BAR_INK),
        ),
    ];
    let (mut spans, mut spots, mut at) = (Vec::new(), Vec::new(), 0);
    for (label, what, style) in tabs {
        let tab = Span::styled(format!(" {label} "), style);
        let width = tab.width();
        spots.push(Spot {
            rows: (y, y),
            from: at,
            to: at + width - 1,
            what,
        });
        at += width;
        spans.push(tab);
    }
    let right = " Ctrl-C close ";
    let pad = usize::from(cols).saturating_sub(at + right.len()).max(1);
    spots.push(Spot {
        rows: (y, y),
        from: at + pad,
        to: at + pad + right.len() - 1,
        what: Some(Tab::Close),
    });
    spans.push(Span::styled(
        format!("{}{right}", " ".repeat(pad)),
        on_bar.fg(MUTED),
    ));
    (Line::from(spans), spots)
}

/// What a click is for, if it's on something.
pub(crate) fn clicked(key: Option<Key>, spots: &[Spot]) -> Option<Tab> {
    let Some(Key::Click { x, y }) = key else {
        return None;
    };
    let (x, y) = (usize::from(x), usize::from(y));
    spots
        .iter()
        .find(|s| s.rows.0 <= y && y <= s.rows.1 && s.from <= x && x <= s.to)
        .and_then(|s| s.what)
}

/// What a key or click on Home is for: F2 and Enter show the terminal, Ctrl-C closes.
pub(crate) fn what(key: Option<Key>, spots: &[Spot]) -> Option<Tab> {
    clicked(key, spots).or(match key {
        Some(Key::F2 | Key::Enter) => Some(Tab::Watch),
        Some(Key::CtrlC) => Some(Tab::Close),
        _ => None,
    })
}
