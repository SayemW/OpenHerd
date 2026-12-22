//! The key to press next, in its box on Home: what Enter does, and for whom.

use ratatui::text::{Line, Span};

use super::boxes::{SIDES, boxed, button};
use super::list::Row;
use super::look::{MUTED, paint, strong};
use super::page::{indented, plain, raw, target};
use super::projects::{WIDE, column, padded, widest};
use super::wrap::wrap;
use super::{Agent, Now, State};

/// How many of the agents that need their person it names.
const NAMED: usize = 3;

/// The box, on a page `cols` wide. Nothing while the agent that's picked starts. `alone`: Home is
/// about that agent.
pub(crate) fn key(v: &Now, picked: &Row, alone: bool, cols: usize) -> Vec<Line<'static>> {
    let next = target(v, picked);
    let wide = cols.saturating_sub(4).min(WIDE);
    let inside = wide.saturating_sub(SIDES);
    let need: Vec<&Agent> = v.agents.iter().filter(|a| a.state.needs_person()).collect();
    let mut lines = Vec::new();
    let mut enter = vec![button("Enter"), Span::raw("  ")];
    if let (Some(a), Row::Home, 2..) = (next, picked, need.len()) {
        lines.extend(all_who_need(&need, inside));
        let verb = if matches!(a.state, State::Asking(_)) {
            "Answer"
        } else {
            "Open"
        };
        enter.extend([
            strong(format!("{verb} {}", name(a))),
            paint("   ↑↓ for the others", MUTED),
        ]);
    } else {
        let Some((why, does)) = one(next, alone) else {
            return Vec::new();
        };
        let why = why.map_or_default(|why| wrap(&why, inside));
        lines.extend(why.into_iter().map(|w| Line::from(strong(w))));
        enter.push(strong(does));
    }
    lines.push(Line::from(enter));
    boxed(&lines, wide)
        .into_iter()
        .map(|l| indented(l.spans))
        .collect()
}

/// An agent's name, as it's mentioned.
fn name(a: &Agent) -> String {
    format!("@{}", plain(&a.name))
}

/// What an agent needs its person for: it "asks you something".
fn need(a: &Agent) -> String {
    match &a.state {
        State::OutOfUsage(Some(back)) => {
            format!("is out of usage: {} says {}", plain(&a.cli), plain(back))
        }
        State::OutOfUsage(None) => "is out of usage".into(),
        _ => "asks you something".into(),
    }
}

/// Each agent that needs its person, a line each: why, and in which project if `cols` has room.
fn all_who_need(all: &[&Agent], cols: usize) -> Vec<Line<'static>> {
    let some = &all[..all.len().min(NAMED)];
    let who = column(some.iter().map(|a| name(a)));
    let why = widest(some.iter().map(|a| need(a)));
    let project = widest(some.iter().map(|a| plain(&a.project)));
    let fits = who + why + project + 4 <= cols;
    let mut lines: Vec<Line<'static>> = some
        .iter()
        .map(|a| {
            [strong(padded(&name(a), who)), raw(&padded(&need(a), why))]
                .into_iter()
                .chain(fits.then(|| paint(plain(&a.project), MUTED)))
                .collect()
        })
        .collect();
    if all.len() > NAMED {
        let more = format!("and {} more", all.len() - NAMED);
        lines.push(Line::from(paint(more, MUTED)));
    }
    lines
}

/// Why to press it, if there's a reason, and what it does with this agent. None while it starts.
fn one(target: Option<&Agent>, alone: bool) -> Option<(Option<String>, String)> {
    let Some(a) = target else {
        return Some((None, "Add an agent".into()));
    };
    let (who, project) = (name(a), plain(&a.project));
    Some(match &a.state {
        State::Working | State::Waiting if alone => {
            (None, "Watch it work, or tell it something".into())
        }
        State::Working | State::Waiting => (None, format!("Watch {who}, or tell it something")),
        State::Asking(_) => (Some(format!("{who} {}", need(a))), "Answer it".into()),
        State::OutOfUsage(_) => (Some(format!("{who} {}", need(a))), "Open it".into()),
        State::Stopped => (Some(format!("{who} stopped")), "Start it again".into()),
        State::Leaving => (
            Some(format!("{who} is leaving {project}")),
            "Keep it here".into(),
        ),
        State::Left(ago) => (
            Some(format!("{who} left {project} {ago}")),
            "Bring it back".into(),
        ),
        State::Starting => return None,
    })
}
