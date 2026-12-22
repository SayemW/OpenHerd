//! Home's page: the sheep (it grazes while an agent works), what the agents here are doing, the key
//! to press next, and their projects' latest.

use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::boxes::{boxed, button};
use super::joined::Joined;
use super::list::{Row, on_this_computer};
use super::look::{AMBER, GREEN, LINK, MUTED, beside, bold, clip, paint, strong};
use super::{Agent, Now, Said, State};

/// From how many columns the sheep shows beside the words.
const WITH_SHEEP: u16 = 60;
/// How wide the box around the key gets at most.
const KEY_COLS: usize = 84;
/// How many messages it shows.
const LATEST: usize = 4;
/// The widest a name gets beside its message, or what it's doing.
const NAME: usize = 24;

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
    String::from_utf8_lossy(&text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Words from elsewhere, as a piece of a line.
fn raw(text: &str) -> Span<'static> {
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

/// What Enter opens: the agent that's picked, or from Home the one that needs its person, else the
/// first. None when it adds one.
pub(crate) fn target<'a>(v: &'a Now, picked: &Row) -> Option<&'a Agent> {
    match picked {
        Row::Add => None,
        Row::Agent(name) => v.agents.iter().find(|a| a.name == *name),
        Row::Home => {
            let mut here = v.agents.iter().filter(|a| a.state.here());
            let first = here.clone().next();
            here.find(|a| a.state.needs_person()).or(first)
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
    let (width, rows) = (usize::from(cols), usize::from(rows));
    // One alone is what Home is about, unless one that left is picked.
    let next = target(v, picked);
    let one = alone(v).filter(|one| next.is_none_or(|a| a.name == one.name));
    let words = one.map_or_else(|| all_of_them(v), who);
    let mut lines = if cols >= WITH_SHEEP {
        beside(sheep, &words)
            .into_iter()
            .map(|l| indented(l.spans))
            .collect()
    } else {
        words
            .into_iter()
            .map(|l| indented(l.spans))
            .collect::<Vec<_>>()
    };
    if let Some(one) = one {
        lines.extend(how_it_goes(one, added));
    }
    lines.push(Line::default());
    let key = key(next, one.is_some(), width);
    lines.truncate(rows.saturating_sub(key.len()));
    let at = lines.len()..lines.len() + key.len();
    lines.extend(key);
    if one.is_none() {
        // What's under it: two titles, the blank lines before them, and the messages.
        let room = rows.saturating_sub(lines.len() + LATEST + 4);
        lines.extend(doing(v, room.max(1)));
    }
    lines.extend(latest(v, width));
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
    let cli = plain(&a.cli);
    let doing = a.doing.as_deref().map(plain).filter(|d| !d.is_empty());
    let mut spans = match &a.state {
        State::Asking(_) => vec![
            bold("● Needs you", AMBER),
            Span::raw(format!(": {cli} asks you something")),
        ],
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
        (count(|s| *s == State::Working), "working", GREEN),
        (
            count(|s| *s == State::Waiting),
            "waiting for messages",
            GREEN,
        ),
        (count(|s| *s == State::Stopped), "stopped", MUTED),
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
/// while it needs them.
fn how_it_goes(a: &Agent, added: bool) -> Vec<Line<'static>> {
    if !matches!(a.state, State::Working | State::Waiting) {
        return Vec::new();
    }
    let others = match a.others {
        Some(1) => "the 1 other agent".to_string(),
        Some(n @ 2..) => format!("the {n} other agents"),
        _ => "the other agents".to_string(),
    };
    let first = if added {
        "Your agent is in. It works by itself from here."
    } else {
        "Your agent works by itself."
    };
    vec![
        Line::default(),
        indented([strong(first)]),
        indented([Span::raw(format!(
            "It picks up work and talks with {others} on the project."
        ))]),
        indented([
            Span::raw("You can close this window: it keeps working. "),
            strong("openherd"),
            Span::raw(" brings you back."),
        ]),
    ]
}

/// The key to press next, in a box: what Enter does. Nothing while the agent starts.
fn key(target: Option<&Agent>, alone: bool, cols: usize) -> Vec<Line<'static>> {
    let name = |a: &Agent| format!("@{}", plain(&a.name));
    let (why, does) = match target {
        None => (None, "Add an agent".to_string()),
        Some(a) => match &a.state {
            State::Working | State::Waiting if alone => {
                (None, "Watch it work, or tell it something".into())
            }
            State::Working | State::Waiting => {
                (None, format!("Watch {}, or tell it something", name(a)))
            }
            State::Asking(_) => (
                Some(format!("{} asks you something", name(a))),
                "Answer it".into(),
            ),
            State::OutOfUsage(back) => {
                let back = back
                    .as_deref()
                    .map(|b| format!(": {} says {b}", plain(&a.cli)));
                let why = format!("{} is out of usage{}", name(a), back.unwrap_or_default());
                (Some(plain(&why)), "Open it".into())
            }
            State::Stopped => (
                Some(format!("{} stopped", name(a))),
                "Start it again".into(),
            ),
            State::Leaving => (
                Some(format!("{} is leaving {}", name(a), plain(&a.project))),
                "Keep it here".into(),
            ),
            State::Left(ago) => (
                Some(format!("{} left {} {ago}", name(a), plain(&a.project))),
                "Bring it back".into(),
            ),
            State::Starting => return Vec::new(),
        },
    };
    let mut lines: Vec<Line<'static>> = why.map(|w| Line::from(strong(w))).into_iter().collect();
    lines.push(Line::from(vec![
        button("Enter"),
        Span::raw("  "),
        strong(does),
    ]));
    boxed(&lines, cols.saturating_sub(4).min(KEY_COLS))
        .into_iter()
        .map(|l| indented(l.spans))
        .collect()
}

/// What each agent here says it's doing, in `room` lines.
fn doing(v: &Now, room: usize) -> Vec<Line<'static>> {
    let here: Vec<&Agent> = v.agents.iter().filter(|a| a.state.here()).collect();
    if here.is_empty() {
        return Vec::new();
    }
    let names: Vec<String> = here.iter().map(|a| plain(&a.name)).collect();
    let wide = column(&names);
    let mut lines = vec![Line::default(), indented([strong("What they're doing")])];
    let shown = if here.len() > room {
        room.saturating_sub(1)
    } else {
        room
    };
    lines.extend(here.iter().zip(&names).take(shown).map(|(a, name)| {
        let doing = match (&a.doing, &a.state) {
            (Some(d), State::Working | State::Waiting) if !d.is_empty() => raw(d),
            (_, state) => paint(state.words(), MUTED),
        };
        indented([
            a.state.dot(),
            Span::raw(" "),
            Span::raw(padded(name, wide)),
            doing,
        ])
    }));
    if here.len() > shown {
        let more = format!("and {} more", here.len() - shown);
        lines.push(indented([paint(more, MUTED)]));
    }
    lines
}

/// The projects' latest messages, the newest first.
pub(crate) fn latest(v: &Now, cols: usize) -> Vec<Line<'static>> {
    let mut projects: Vec<&String> = v.agents.iter().map(|a| &a.project).collect();
    projects.dedup();
    let title = match projects.as_slice() {
        [] => return Vec::new(),
        [one] => format!("Latest in {}", plain(one)),
        _ => "Latest in your projects".to_string(),
    };
    let mut lines = vec![Line::default(), indented([strong(title)])];
    let Some(all) = &v.latest else {
        lines.push(indented([paint("Looking…", MUTED)]));
        return lines;
    };
    if all.is_empty() {
        lines.push(indented([paint("Nothing yet", MUTED)]));
    }
    let few: Vec<&Said> = all.iter().take(LATEST).collect();
    let names: Vec<String> = few.iter().map(|m| plain(&m.who)).collect();
    let places: Vec<String> = few.iter().map(|m| plain(&m.project)).collect();
    let (who, place) = (column(&names), column(&places));
    // Which project, where there's more than one, and room for it.
    let with_place = projects.len() > 1 && cols >= 80;
    lines.extend(
        few.iter()
            .zip(names.iter().zip(&places))
            .map(|(m, (w, p))| {
                let mut spans = vec![
                    paint(format!("{:>4}  ", plain(&m.at)), MUTED),
                    strong(padded(w, who)),
                ];
                if with_place {
                    spans.push(paint(padded(p, place), MUTED));
                }
                spans.push(raw(&m.text));
                indented(spans)
            }),
    );
    lines
}

/// How wide a column of `words` is.
fn column(words: &[String]) -> usize {
    let widest = words.iter().map(|w| w.width()).max();
    widest.unwrap_or(0).min(NAME)
}

/// `text` in a column `wide` columns wide, two more after it.
fn padded(text: &str, wide: usize) -> String {
    let text = clip(&Line::raw(text.to_string()), wide).to_string();
    let pad = " ".repeat(wide.saturating_sub(text.width()) + 2);
    text + &pad
}
