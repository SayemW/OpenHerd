//! The tabs at the bottom of an agent's window: OpenHerd, F1 Home, F2 its CLI, and Ctrl-C stop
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
    /// Stopping the agent (it asks first).
    Stop,
}

/// Where a tab of the bar can be clicked: its first and last column (from 0), and what for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    /// Its first column.
    pub(crate) from: usize,
    /// Its last column.
    pub(crate) to: usize,
    /// What it's for: none for the name, OpenHerd.
    pub(crate) what: Option<Tab>,
}

/// The tabs, `cols` wide, for an agent whose CLI is `cli`, and where each can be clicked.
pub(crate) fn bar(cli: &str, cols: u16) -> (Line<'static>, Vec<Spot>) {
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
            from: at,
            to: at + width - 1,
            what,
        });
        at += width;
        spans.push(tab);
    }
    let right = " Ctrl-C stop ";
    let pad = usize::from(cols).saturating_sub(at + right.len()).max(1);
    spots.push(Spot {
        from: at + pad,
        to: at + pad + right.len() - 1,
        what: Some(Tab::Stop),
    });
    spans.push(Span::styled(
        format!("{}{right}", " ".repeat(pad)),
        on_bar.fg(MUTED),
    ));
    (Line::from(spans), spots)
}

/// What a click on the bar (the screen's last row, of `rows`) is for, if anything.
pub(crate) fn clicked(key: Option<Key>, spots: &[Spot], rows: u16) -> Option<Tab> {
    let Some(Key::Click { x, y }) = key else {
        return None;
    };
    let x = usize::from(x);
    spots
        .iter()
        .find(|s| y + 1 == rows && s.from <= x && x <= s.to)
        .and_then(|s| s.what)
}

/// What a key or click on Home is for: F2 and Enter show the terminal, Ctrl-C stops.
pub(crate) fn what(key: Option<Key>, spots: &[Spot], rows: u16) -> Option<Tab> {
    clicked(key, spots, rows).or(match key {
        Some(Key::F2 | Key::Enter) => Some(Tab::Watch),
        Some(Key::CtrlC) => Some(Tab::Stop),
        _ => None,
    })
}
