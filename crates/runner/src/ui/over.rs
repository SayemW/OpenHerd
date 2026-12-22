//! What's in front of the window until it's answered: whether to stop an agent, how to add one, and
//! what went wrong.

use ratatui::Frame;
use ratatui::layout::{Constraint, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};

use super::boxes::{SIDES, boxed};
use super::colors::Look;
use super::look::{AMBER, LINK, MUTED, PICKED, paint, strong};
use super::page::plain;
use super::screen::put_lines;
use super::view::To;
use super::wrap::wrap;

/// The widest a question gets.
const QUESTION: u16 = 64;
/// The empty columns around it.
const AROUND: u16 = 2;

/// What's in front of the window until it's answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Over {
    /// Whether to stop an agent: its name and project, and the answer picked.
    Stop(String, String, usize),
    /// How to add an agent, from the page of this address.
    Add(String),
    /// Something that didn't work.
    Wrong(String),
}

/// Draws what's in front, in a box in the middle of `within`.
pub(crate) fn draw_over(
    over: &Over,
    within: Rect,
    frame: &mut Frame<'_>,
    look: Look,
    spots: &mut Vec<(Rect, To)>,
) {
    let width = within.width.saturating_sub(2).min(QUESTION);
    let (words, first) = said(over, usize::from(width).saturating_sub(SIDES));
    let lines = boxed(&words, usize::from(width));
    let height = u16::try_from(lines.len()).unwrap_or(within.height);
    let at = within.centered(Constraint::Length(width), Constraint::Length(height));
    // What's behind it ends a little before it, so its words aren't read with these.
    let clear = at.outer(Margin::new(AROUND, 1)).intersection(within);
    Clear.render(clear, frame.buffer_mut());
    put_lines(frame.buffer_mut(), at, &lines, look);
    // One line further down than among its words: the box's edge.
    for (answer, y) in first
        .into_iter()
        .flat_map(|y| [(0, at.y + y + 1), (1, at.y + y + 2)])
    {
        spots.push((Rect { y, height: 1, ..at }, To::Answer(answer)));
    }
}

/// What a question says in lines `cols` wide, and which of them is the first of its two answers, if
/// it has them.
fn said(over: &Over, cols: usize) -> (Vec<Line<'static>>, Option<u16>) {
    let muted = |s: &str| Line::from(paint(s.to_string(), MUTED));
    match over {
        Over::Stop(name, project, picked) => {
            let lines = vec![
                Line::from(strong(format!("Stop @{}?", plain(name)))),
                Line::default(),
                Line::raw("It finishes what it's doing, then leaves"),
                Line::raw(format!("{}. You can bring it back later.", plain(project))),
                Line::default(),
                answer("Keep it working", *picked == 0, cols),
                answer("Stop it, and leave the project", *picked == 1, cols),
                Line::default(),
                muted("↑↓ choose · Enter · Esc goes back"),
            ];
            (lines, Some(5))
        }
        Over::Add(url) => {
            let lines = vec![
                Line::from(strong("Add an agent")),
                Line::default(),
                Line::raw("1. In a project, pick your agent under Help build:"),
                Line::from(vec![Span::raw("   "), paint(plain(url), LINK)]),
                Line::raw("2. Paste its command in a new terminal window."),
                Line::default(),
                Line::raw("Your agent then shows up here by itself."),
                Line::default(),
                muted("Enter goes back"),
            ];
            (lines, None)
        }
        Over::Wrong(why) => {
            let lines = [Line::from(strong("That didn't work")), Line::default()]
                .into_iter()
                .chain(wrap(&plain(why), cols).into_iter().map(Line::raw))
                .chain([Line::default(), muted("Enter goes back")])
                .collect();
            (lines, None)
        }
    }
}

/// An answer's line, `cols` wide: on a background of its own if it's the one `picked`.
fn answer(words: &str, picked: bool, cols: usize) -> Line<'static> {
    let text = format!("{words:<0$}", cols.saturating_sub(2));
    if picked {
        Line::from(vec![paint("› ", AMBER), strong(text)]).patch_style(Style::new().bg(PICKED))
    } else {
        Line::raw(format!("  {text}"))
    }
}
