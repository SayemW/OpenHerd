//! The list of the agents on this computer, and last those that left: on the left of a wide window,
//! each its project with its name under it, or across a small one, each in a line. A project often
//! has one agent here, so it has no heading of its own.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::letters::letters;
use super::look::{AMBER, GREEN, MUTED, PICKED, RULE, bold, clip, paint, strong};
use super::page::{indented, plain};
use super::projects::{column, padded};
use super::{Agent, Now, State};

/// How wide the list on the left is.
pub(crate) const COLS: u16 = 30;
/// The fewest columns that say what an agent is doing: in fewer, nothing does.
const DOING: usize = 10;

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
        matches!(self, Self::Asking(_))
    }

    /// Whether the agent can't go on now: it needs its person, or its app's usage back, with
    /// which it goes on by itself.
    pub(crate) fn held_up(&self) -> bool {
        self.needs_person() || matches!(self, Self::OutOfUsage(_))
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

    /// Its dot: full while it's busy or needs its person, a ring while it isn't, none once it left.
    pub(crate) fn dot(&self) -> Span<'static> {
        match self {
            Self::Working => paint("●", GREEN),
            Self::Asking(_) | Self::OutOfUsage(_) => paint("●", AMBER),
            Self::Waiting => paint("○", GREEN),
            Self::Left(_) => Span::raw(" "),
            _ => paint("○", MUTED),
        }
    }

    /// Its words, in its color; for one that left, how long ago: its group says that it did.
    fn said(&self) -> Span<'static> {
        match self {
            Self::Working => paint(self.words(), GREEN),
            Self::Left(ago) => paint(ago.clone(), MUTED),
            s if s.held_up() => bold(s.words(), AMBER),
            _ => paint(self.words(), MUTED),
        }
    }
}

/// The agents in their projects, or those that left (`here` or not).
fn those(v: &Now, here: bool) -> impl Iterator<Item = &Agent> {
    v.agents.iter().filter(move |a| a.state.here() == here)
}

/// The rows that can be picked, top to bottom: Home too if the list has it (`home`).
pub(crate) fn rows(v: &Now, home: bool) -> Vec<Row> {
    home.then_some(Row::Home)
        .into_iter()
        .chain([Row::Add])
        .chain(
            those(v, true)
                .chain(those(v, false))
                .map(|a| Row::Agent(a.name.clone())),
        )
        .collect()
}

/// The list on the left, `rows` tall: Home, adding an agent, the agents, and at the bottom those
/// that left, by their names alone. `picked` stands out. The name over it is in the site's
/// letters where all of it fits under them.
pub(crate) fn narrow(v: &Now, picked: &Row, rows: usize) -> Vec<Entry> {
    let cols = usize::from(COLS);
    let row = |a: &Agent, line| entry(line, Some((Row::Agent(a.name.clone()), picked, cols)));
    let home = indented([Span::raw("⌂ Home")]);
    let mut list = vec![
        entry(home, Some((Row::Home, picked, cols))),
        add(picked, cols),
    ];
    for a in those(v, true) {
        list.extend([
            gap(),
            row(a, state_line(a, &a.project, cols)),
            row(a, name_line(a, cols)),
        ]);
    }
    let mut past = past(v, cols);
    past.extend(those(v, false).map(|a| row(a, state_line(a, &a.name, cols))));
    let mut all = name_over(rows.saturating_sub(list.len() + past.len()));
    all.extend(list);
    // What's free is above those that left, but for a row under them.
    let free = rows.saturating_sub(all.len() + past.len());
    all.extend(std::iter::repeat_with(gap).take(free.saturating_sub(1)));
    all.extend(past);
    all
}

/// "OpenHerd" over the list, with a gap under it: in the site's letters if they fit in `room`
/// rows, else in a line.
fn name_over(room: usize) -> Vec<Entry> {
    let mut big = vec![gap(), gap()];
    big.extend(
        letters()
            .into_iter()
            .map(|l| entry(indented(l.spans), None)),
    );
    big.push(gap());
    if big.len() <= room {
        big
    } else {
        vec![gap(), entry(indented([strong("OpenHerd")]), None), gap()]
    }
}

/// The list across a window `cols` wide, with what each agent is doing.
pub(crate) fn wide(v: &Now, picked: &Row, cols: usize) -> Vec<Entry> {
    let widths = (
        column(v.agents.iter().map(|a| plain(&a.project))),
        column(v.agents.iter().map(|a| plain(&a.name))),
    );
    let agent = |a: &Agent| {
        let row = (Row::Agent(a.name.clone()), picked, cols);
        entry(one_line(a, widths, cols), Some(row))
    };
    let here = paint(
        format!("   {}", on_this_computer(those(v, true).count())),
        MUTED,
    );
    let mut list = vec![
        gap(),
        entry(indented([strong("OpenHerd"), here]), None),
        gap(),
        add(picked, cols),
    ];
    let mut here = those(v, true).map(agent).peekable();
    list.extend(here.peek().is_some().then(gap));
    list.extend(here);
    list.extend(past(v, cols));
    list.extend(those(v, false).map(agent));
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

/// As much of `list` as fits in `rows`, with `picked` in it: what's above goes first. If any that
/// can be picked are below, the last row says how many.
pub(crate) fn fit(list: Vec<Entry>, picked: &Row, rows: usize) -> Vec<Entry> {
    let at = list.iter().rposition(|e| e.row.as_ref() == Some(picked));
    let from = |rows: usize| at.map_or(0, |at| (at + 1).saturating_sub(rows));
    let below = |rows: usize| {
        let (shown, rest) = list.split_at((from(rows) + rows).min(list.len()));
        let mut rest: Vec<&Row> = rest.iter().filter_map(|e| e.row.as_ref()).collect();
        rest.retain(|row| !shown.iter().any(|e| e.row.as_ref() == Some(*row)));
        rest.dedup();
        rest.len()
    };
    if below(rows) == 0 {
        return list.into_iter().skip(from(rows)).take(rows).collect();
    }
    let rows = rows.saturating_sub(1);
    let more = paint(format!("↓ {} more", below(rows)), MUTED);
    let shown = list.into_iter().skip(from(rows)).take(rows);
    shown.chain([entry(indented([more]), None)]).collect()
}

/// What's over the agents that left: a gap, what they are, and a line to the list's edge. Nothing
/// if there are none.
fn past(v: &Now, cols: usize) -> Vec<Entry> {
    if those(v, false).next().is_none() {
        return Vec::new();
    }
    let name = "Past agents ";
    let rule = "─".repeat(cols.saturating_sub(name.width() + 4));
    let title = indented([paint(name, MUTED), paint(rule, RULE)]);
    vec![gap(), entry(title, None)]
}

/// What an agent's row starts with, a name: muted for one that left.
fn shade(a: &Agent, name: String) -> Span<'static> {
    if a.state.here() {
        strong(name)
    } else {
        paint(name, MUTED)
    }
}

/// An agent in the list on the left: what it's `called` there and its state.
fn state_line(a: &Agent, called: &str, cols: usize) -> Line<'static> {
    let said = a.state.said();
    // Two columns, the dot and a space; one before the state, and two after it.
    let room = cols.saturating_sub(said.width() + 7);
    let name = clip(&Line::raw(plain(called)), room).to_string();
    let pad = " ".repeat(room.saturating_sub(name.width()) + 1);
    indented([
        a.state.dot(),
        Span::raw(" "),
        shade(a, name),
        Span::raw(pad),
        said,
    ])
}

/// Its name, under them.
fn name_line(a: &Agent, cols: usize) -> Line<'static> {
    let name = paint(plain(&a.name), MUTED);
    clip(&indented([Span::raw("  "), name]), cols.saturating_sub(1))
}

/// An agent across a small window: its project and its name (as wide as `widths`), what it's doing,
/// and its state.
fn one_line(a: &Agent, widths: (usize, usize), cols: usize) -> Line<'static> {
    let said = a.state.said();
    let room = cols.saturating_sub(said.width() + 4);
    // Two columns, the dot and a space; two after each name.
    let left = room.saturating_sub(widths.0 + widths.1 + 8);
    let doing = a.doing.as_deref().map(plain);
    let doing = doing.filter(|d| d.width().min(DOING) <= left);
    let name = plain(&a.name);
    let line = indented([
        a.state.dot(),
        Span::raw(" "),
        shade(a, padded(&plain(&a.project), widths.0)),
        paint(
            doing
                .as_ref()
                .map_or(name.clone(), |_| padded(&name, widths.1)),
            MUTED,
        ),
        Span::raw(doing.unwrap_or_default()),
    ]);
    let mut line = clip(&line, room);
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
