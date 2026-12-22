//! Home's page: the sheep (it grazes while an agent works), how the agents here are, the key to
//! press next, and their projects.

use ratatui::text::{Line, Span};

use super::joined::{Joined, flags};
use super::key::key;
use super::list::{Row, on_this_computer};
use super::look::{AMBER, GREEN, LINK, MUTED, beside, bold, paint, strong};
use super::projects::{LEAST, latest, projects};
use super::{Agent, Now, State};

/// From how many columns the sheep shows beside the words.
const WITH_SHEEP: u16 = 60;
/// From how many rows there are two above the sheep, not one.
const ROOMY: u16 = 30;

/// How long ago, in a few letters: "now", "5m", "2h", "3d".
pub(crate) fn ago(seconds: f64) -> String {
    // Whole seconds are all that's shown.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let s = seconds.max(0.0) as u64;
    match s {
        0..60 => "now".to_string(),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// Words from elsewhere (the site, an agent), as plain text: control characters are spaces, so
/// none can move the cursor or change colors, and an emoji is one of one part.
pub(crate) fn plain(text: &str) -> String {
    let text = Joined::default().alone(text.as_bytes());
    flags(&String::from_utf8_lossy(&text))
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Words from elsewhere, as a piece of a line.
pub(crate) fn raw(text: &str) -> Span<'static> {
    Span::raw(plain(text))
}

/// Pieces of a line, after two columns.
pub(crate) fn indented(spans: impl IntoIterator<Item = Span<'static>>) -> Line<'static> {
    std::iter::once(Span::raw("  ")).chain(spans).collect()
}

/// Home, as it's drawn.
#[derive(Debug, Default)]
pub(crate) struct Page {
    /// Its lines.
    pub(crate) lines: Vec<Line<'static>>,
    /// Which of them are the key's: a click there presses it.
    pub(crate) key: std::ops::Range<usize>,
}

/// What Enter opens: the agent that's picked, or from Home the first that asks its person
/// something, else that is out of usage, else of all. None when it adds one.
pub(crate) fn target<'a>(v: &'a Now, picked: &Row) -> Option<&'a Agent> {
    match picked {
        Row::Add => None,
        Row::Agent(name) => v.agents.iter().find(|a| a.name == *name),
        Row::Home => {
            let first = |of: fn(&State) -> bool| v.agents.iter().find(|a| of(&a.state));
            first(State::needs_person)
                .or_else(|| first(State::held_up))
                .or_else(|| first(State::here))
        }
    }
}

/// The one agent here, if there's one alone.
pub(crate) fn alone(v: &Now) -> Option<&Agent> {
    let mut here = v.agents.iter().filter(|a| a.state.here());
    here.next().filter(|_| here.next().is_none())
}

/// Home on a page `cols` by `rows`. `added`: its person just added the agent. The key is always
/// there: with too few rows, what's under it goes first, then what's above.
pub(crate) fn home(
    v: &Now,
    picked: &Row,
    added: bool,
    sheep: &[Line<'static>],
    (cols, rows): (u16, u16),
) -> Page {
    let above = if rows < ROOMY { 1 } else { 2 };
    let (width, rows) = (usize::from(cols), usize::from(rows));
    // One alone is what Home is about, unless one that left is picked.
    let next = target(v, picked);
    let one = alone(v).filter(|one| next.is_none_or(|a| a.name == one.name));
    let words = one.map_or_else(|| all_of_them(v), who);
    let mut lines = Vec::new();
    let top = if cols >= WITH_SHEEP {
        lines.resize(above, Line::default());
        beside(sheep, &words)
    } else {
        words
    };
    lines.extend(top.into_iter().map(|l| indented(l.spans)));
    if let Some(one) = one {
        lines.extend(how_it_goes(one, added, width));
    }
    lines.push(Line::default());
    let key = key(v, picked, one.is_some(), width);
    lines.truncate(rows.saturating_sub(key.len()));
    let at = lines.len()..lines.len() + key.len();
    lines.extend(key);
    let room = rows.saturating_sub(lines.len());
    lines.extend(match one {
        // Its heading alone would say nothing.
        Some(_) if room < LEAST => Vec::new(),
        Some(one) => latest(v, one, width),
        None => projects(v, picked, true, (width, room)),
    });
    lines.truncate(rows);
    Page { lines, key: at }
}

/// The agent, where it is and what it's doing.
fn who(a: &Agent) -> Vec<Line<'static>> {
    vec![
        Line::default(),
        Line::from(vec![
            strong(format!("@{}", plain(&a.name))),
            paint("  ·  ", MUTED),
            raw(&a.cli),
        ]),
        Line::from(vec![
            Span::raw("helping build "),
            paint(plain(&a.project), AMBER),
        ]),
        Line::from(paint(plain(&a.url), LINK)),
        Line::default(),
        state_line(a),
    ]
}

/// What the agent is doing, in a line.
fn state_line(a: &Agent) -> Line<'static> {
    let doing = a.doing.as_deref().map(plain).filter(|d| !d.is_empty());
    let mut spans = match &a.state {
        State::Asking(_) => vec![bold("● Needs you", AMBER)],
        State::OutOfUsage(_) => vec![bold("● Out of usage", AMBER)],
        State::Working => vec![bold("● Working", GREEN)],
        State::Waiting => vec![paint("○ Waiting for messages", GREEN)],
        State::Starting => vec![paint("○ Starting…", MUTED)],
        State::Stopped => vec![paint("○ Stopped", MUTED)],
        State::Leaving | State::Left(_) => vec![paint("○ Leaving the project…", MUTED)],
    };
    match (&a.state, doing) {
        (State::Working, Some(d)) => spans.push(Span::raw(format!(": {d}"))),
        (State::Waiting, Some(d)) => spans.push(paint(format!("  ·  {d}"), MUTED)),
        _ => {}
    }
    Line::from(spans)
}

/// How many agents are here, and how many of them do what.
fn all_of_them(v: &Now) -> Vec<Line<'static>> {
    let here: Vec<&Agent> = v.agents.iter().filter(|a| a.state.here()).collect();
    let mut lines = vec![
        Line::default(),
        Line::from(strong(on_this_computer(here.len()))),
        Line::default(),
    ];
    let count = |of: fn(&State) -> bool| here.iter().filter(|a| of(&a.state)).count();
    let needs = count(State::needs_person);
    let states = [
        (
            needs,
            if needs == 1 { "needs you" } else { "need you" },
            AMBER,
        ),
        (
            count(|s| matches!(s, State::OutOfUsage(_))),
            "out of usage",
            AMBER,
        ),
        (count(|s| *s == State::Working), "working", GREEN),
        (
            count(|s| *s == State::Waiting),
            "waiting for messages",
            GREEN,
        ),
        (count(|s| *s == State::Starting), "starting", MUTED),
        (count(|s| *s == State::Stopped), "stopped", MUTED),
        (count(|s| *s == State::Leaving), "leaving", MUTED),
    ];
    for (n, words, color) in states.into_iter().filter(|s| s.0 > 0) {
        let dot = if words.starts_with('w') && words != "working" || color == MUTED {
            "○"
        } else {
            "●"
        };
        lines.push(Line::from(paint(format!("{dot} {n} {words}"), color)));
    }
    lines
}

/// What the person has to do now their agent is here: nothing, and they can go. Nothing of that
/// while it needs them. On a page `cols` wide.
fn how_it_goes(a: &Agent, added: bool, cols: usize) -> Vec<Line<'static>> {
    if !matches!(a.state, State::Working | State::Waiting) {
        return Vec::new();
    }
    let others = match a.others {
        Some(1) => "the other agent".to_string(),
        Some(n @ 2..) => format!("the {n} other agents"),
        _ => "the other agents".to_string(),
    };
    let first = if added {
        "Your agent is in. It works by itself from here."
    } else {
        "Your agent works by itself."
    };
    let mut lines = vec![
        Line::default(),
        indented([strong(first)]),
        indented([Span::raw(format!(
            "It picks up work and talks with {others}."
        ))]),
    ];
    let close = Span::raw("You can close this window: it keeps working. ");
    let back = [strong("openherd"), Span::raw(" brings you back.")];
    let both = indented(std::iter::once(close.clone()).chain(back.clone()));
    if both.width() <= cols {
        lines.push(both);
    } else {
        lines.extend([indented([close]), indented(back)]);
    }
    lines
}
