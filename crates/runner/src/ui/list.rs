//! The list of the agents on this computer, a project at a time: on the left of a wide window, or
//! across a small one.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::look::{AMBER, GREEN, MUTED, PICKED, bold, clip, paint, strong};
use super::page::{indented, plain};
use super::{Agent, Now, State};

/// How wide the list on the left is.
pub(crate) const COLS: u16 = 30;
/// The widest a name gets in the list across a small window.
const NAME: usize = 24;

/// A row that can be picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Row {
    /// Home.
    Home,
    /// The agent of this name.
    Agent(String),
    /// Adding an agent.
    Add,
}

/// A line of the list, and the row it's for, if any.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    /// The line, as wide as the list.
    pub(crate) line: Line<'static>,
    /// What picking it picks.
    pub(crate) row: Option<Row>,
}

impl State {
    /// The state in a word or a few, for a list of agents.
    pub(crate) fn words(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Asking(_) => "needs you",
            Self::OutOfUsage(_) => "out of usage",
            Self::Stopped => "stopped",
            Self::Leaving => "leaving",
            Self::Left(_) => "left",
        }
    }

    /// Whether the agent can't go on until its person does something.
    pub(crate) fn needs_person(&self) -> bool {
        matches!(self, Self::Asking(_) | Self::OutOfUsage(_))
    }

    /// Whether the agent is still in its project.
    pub(crate) fn here(&self) -> bool {
        !matches!(self, Self::Left(_))
    }

    /// Whether it left its project, or is about to.
    pub(crate) fn gone(&self) -> bool {
        matches!(self, Self::Leaving | Self::Left(_))
    }

    /// Whether its terminal is there to be opened.
    pub(crate) fn runs(&self) -> bool {
        !(self.gone() || matches!(self, Self::Starting | Self::Stopped))
    }

    /// Its dot: full while it's busy or needs its person, a ring while it isn't.
    pub(crate) fn dot(&self) -> Span<'static> {
        match self {
            Self::Working => paint("●", GREEN),
            Self::Asking(_) | Self::OutOfUsage(_) => paint("●", AMBER),
            Self::Waiting => paint("○", GREEN),
            _ => paint("○", MUTED),
        }
    }

    /// Its words, in its color; for one that left, how long ago: its group says that it did.
    fn said(&self) -> Span<'static> {
        match self {
            Self::Working => paint(self.words(), GREEN),
            Self::Left(ago) => paint(ago.clone(), MUTED),
            s if s.needs_person() => bold(s.words(), AMBER),
            _ => paint(self.words(), MUTED),
        }
    }
}

/// The rows that can be picked, top to bottom: Home too if the list has it (`home`).
pub(crate) fn rows(v: &Now, home: bool) -> Vec<Row> {
    home.then_some(Row::Home)
        .into_iter()
        .chain(v.agents.iter().map(|a| Row::Agent(a.name.clone())))
        .chain([Row::Add])
        .collect()
}

/// The list on the left: Home, the agents by project, and adding one. `picked` stands out.
pub(crate) fn narrow(v: &Now, picked: &Row) -> Vec<Entry> {
    let cols = usize::from(COLS);
    let mut list = vec![
        gap(),
        entry(indented([strong("OpenHerd")]), None),
        gap(),
        entry(
            indented([Span::raw("Home")]),
            Some((Row::Home, picked, cols)),
        ),
        gap(),
    ];
    agents(&mut list, v, |a| {
        entry(
            narrow_line(a, cols),
            Some((Row::Agent(a.name.clone()), picked, cols)),
        )
    });
    list.push(add(picked, cols));
    list
}

/// The list across a window `cols` wide, with each agent's app and what it's doing.
pub(crate) fn wide(v: &Now, picked: &Row, cols: usize) -> Vec<Entry> {
    let widest = |of: fn(&Agent) -> &String, most: usize| {
        let wide = v.agents.iter().map(|a| plain(of(a)).width()).max();
        wide.unwrap_or(0).min(most)
    };
    let widths = (widest(|a| &a.name, NAME), widest(|a| &a.cli, NAME));
    let here = v.agents.iter().filter(|a| a.state.here()).count();
    let mut list = vec![
        gap(),
        entry(
            indented([
                strong("OpenHerd"),
                paint(format!("   {}", on_this_computer(here)), MUTED),
            ]),
            None,
        ),
        gap(),
    ];
    agents(&mut list, v, |a| {
        entry(
            wide_line(a, widths, cols),
            Some((Row::Agent(a.name.clone()), picked, cols)),
        )
    });
    list.push(add(picked, cols));
    list
}

/// How many agents are on this computer, in words.
pub(crate) fn on_this_computer(agents: usize) -> String {
    match agents {
        0 => "No agents on this computer".into(),
        1 => "1 agent on this computer".into(),
        n => format!("{n} agents on this computer"),
    }
}

/// As much of `list` as fits in `rows`, with `picked` in it: what's above goes first.
pub(crate) fn fit(mut list: Vec<Entry>, picked: &Row, rows: usize) -> Vec<Entry> {
    let at = list.iter().position(|e| e.row.as_ref() == Some(picked));
    let above = at.map_or(0, |at| (at + 1).saturating_sub(rows));
    list.drain(..above);
    list.truncate(rows);
    list
}

/// Adds the agents to `list`, each project's under its name, and those that left under theirs.
fn agents(list: &mut Vec<Entry>, v: &Now, line: impl Fn(&Agent) -> Entry) {
    let mut under = None;
    for a in &v.agents {
        let group = if a.state.here() {
            plain(&a.project)
        } else {
            "Left lately".to_string()
        };
        if under.as_ref() != Some(&group) {
            if under.is_some() {
                list.push(gap());
            }
            list.push(entry(indented([paint(group.clone(), MUTED)]), None));
            under = Some(group);
        }
        list.push(line(a));
    }
    if under.is_some() {
        list.push(gap());
    }
}

/// An agent in the list on the left: its name, and its state if there's room for both.
fn narrow_line(a: &Agent, cols: usize) -> Line<'static> {
    let (name, said) = (plain(&a.name), a.state.said());
    // Two columns, the dot, and a space; one at the end.
    let room = cols - 5;
    let gap = room.saturating_sub(name.width() + said.width());
    let mut spans = vec![a.state.dot(), Span::raw(" "), Span::raw(name)];
    if gap > 0 {
        spans.extend([Span::raw(" ".repeat(gap)), said]);
    }
    clip(&indented(spans), cols - 1)
}

/// An agent across a small window: its name and app (as wide as `widths`), what it's doing, and its
/// state.
fn wide_line(a: &Agent, widths: (usize, usize), cols: usize) -> Line<'static> {
    let column = |text: &str, wide: usize| {
        let text = clip(&Line::raw(plain(text)), wide).to_string();
        let pad = " ".repeat(wide.saturating_sub(text.width()) + 2);
        text + &pad
    };
    let left = indented([
        a.state.dot(),
        Span::raw(" "),
        Span::raw(column(&a.name, widths.0)),
        paint(column(&a.cli, widths.1), MUTED),
        Span::raw(a.doing.as_deref().map_or_default(plain)),
    ]);
    let said = a.state.said();
    let mut line = clip(&left, cols.saturating_sub(said.width() + 4));
    let pad = cols.saturating_sub(line.width() + said.width() + 2);
    line.spans.extend([Span::raw(" ".repeat(pad)), said]);
    line
}

/// The row that adds an agent.
fn add(picked: &Row, cols: usize) -> Entry {
    entry(
        indented([paint("+ Add an agent", AMBER)]),
        Some((Row::Add, picked, cols)),
    )
}

/// An empty line.
fn gap() -> Entry {
    entry(Line::default(), None)
}

/// `line`, for a row: across all `cols` in its own background and in bold if it's the one `picked`.
fn entry(mut line: Line<'static>, row: Option<(Row, &Row, usize)>) -> Entry {
    let Some((row, picked, cols)) = row else {
        return Entry { line, row: None };
    };
    if row == *picked {
        let pad = cols.saturating_sub(line.width());
        line.spans.push(Span::raw(" ".repeat(pad)));
        line = line.patch_style(Style::new().bg(PICKED).add_modifier(Modifier::BOLD));
    }
    Entry {
        line,
        row: Some(row),
    }
}
