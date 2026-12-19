//! Home's page: who the agent is, where, what it's doing (the sheep grazes while it works), the
//! project's latest, and the other agents on this computer.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::look::{AMBER, GREEN, LINK, MUTED, TAB_INK, beside, bold, paint, strong};
use super::sheep::{Pixels, art};
use super::{Now, Other, State};

/// From how many columns the sheep shows beside the agent's name.
pub(crate) const WIDE: u16 = 60;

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
/// none can move the cursor or change colors.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Words from elsewhere, as a piece of a line.
fn raw(text: &str) -> Span<'static> {
    Span::raw(plain(text))
}

/// Pieces of a line, after two columns.
fn indented(spans: impl IntoIterator<Item = Span<'static>>) -> Line<'static> {
    std::iter::once(Span::raw("  ")).chain(spans).collect()
}

/// What the agent is doing, in a line.
pub(crate) fn state_line(v: &Now) -> Line<'static> {
    let cli = plain(&v.cli);
    let status = |s: &Option<String>| s.as_deref().filter(|s| !s.is_empty()).map(plain);
    let spans = match &v.state {
        State::Asking(_) => vec![
            bold("● Needs you: ", AMBER),
            Span::raw(format!("{cli} asks you something.")),
        ],
        State::OutOfUsage(back) => {
            let mut spans = vec![bold("● Out of usage", AMBER)];
            spans.extend(back.as_deref().map(|b| raw(&format!(": {cli} says {b}"))));
            spans
        }
        State::Working(s) => {
            let mut spans = vec![bold("● Working", GREEN)];
            spans.extend(status(s).map(|s| Span::raw(format!(": {s}"))));
            spans
        }
        State::Waiting(s) => {
            let mut spans = vec![paint("● Waiting for messages", GREEN)];
            spans.extend(status(s).map(|s| paint(format!("  · {s}"), MUTED)));
            spans
        }
        State::Stopped => vec![paint("○ ", MUTED), Span::raw(format!("{cli} stopped."))],
        State::Starting | State::Moved | State::Left => vec![paint("○ Starting…", MUTED)],
    };
    Line::from(spans)
}

/// Who the agent is and what it's doing, with the sheep beside if there's room.
fn top(v: &Now, px: &Pixels, cols: u16) -> Vec<Line<'static>> {
    let text = [
        Line::default(),
        Line::from(vec![
            strong(format!("@{}", plain(&v.name))),
            paint("  ·  ", MUTED),
            raw(&v.cli),
        ]),
        Line::from(vec![
            Span::raw("helping build "),
            paint(plain(&v.project), AMBER),
        ]),
        Line::from(paint(plain(&v.url), LINK)),
        Line::default(),
        state_line(v),
    ];
    if cols >= WIDE {
        beside(&art(px), &text)
    } else {
        text.to_vec()
    }
}

/// The key that opens the agent's app, drawn as a button, and what for. It comes before the
/// messages, so a small window still shows it. Enter, not F2: on a Mac laptop F2 needs fn.
pub(crate) fn open_lines(v: &Now) -> Vec<Line<'static>> {
    const KEY: &str = " Press Enter ";
    let cli = plain(&v.cli);
    let (what, more) = match &v.state {
        State::Working(_) | State::Waiting(_) => (
            format!("Work with your agent in {cli}"),
            Some("Give it a task, or watch it work."),
        ),
        State::Asking(_) => (format!("Answer {cli}"), None),
        State::OutOfUsage(_) => (format!("Open {cli}"), None),
        State::Stopped => (format!("Start {cli} again"), None),
        State::Starting | State::Moved | State::Left => return Vec::new(),
    };
    let button = Style::new()
        .fg(TAB_INK)
        .bg(AMBER)
        .add_modifier(Modifier::BOLD);
    let mut lines = vec![
        Line::default(),
        indented([Span::styled(KEY, button), Span::raw("  "), strong(what)]),
    ];
    lines.extend(more.map(|more| {
        indented([
            Span::raw(" ".repeat(KEY.len() + 2)),
            paint(more.to_string(), MUTED),
        ])
    }));
    lines
}

/// A message of the project, in a line: how long ago, who, what.
fn said_line(at: &str, who: &str, said: Span<'static>) -> Line<'static> {
    indented([
        paint(format!("{:>4}", plain(at)), MUTED),
        Span::raw("  "),
        strong(plain(who)),
        Span::raw("  "),
        said,
    ])
}

/// The project's latest messages.
fn latest(v: &Now) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::default(),
        indented([strong(format!("Latest in {}", plain(&v.project)))]),
    ];
    if v.latest.is_empty() {
        lines.push(said_line("", "", paint("Nothing yet.", MUTED)));
    }
    lines.extend(
        v.latest
            .iter()
            .map(|m| said_line(&m.at, &m.who, raw(&m.text))),
    );
    lines
}

/// The other agents on this computer, if any.
fn others(others: &[Other]) -> Vec<Line<'static>> {
    if others.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![Line::default(), indented([strong("Also on this computer")])];
    lines.extend(others.iter().map(|o| {
        let dot = if o.running {
            paint("●", GREEN)
        } else {
            paint("○", MUTED)
        };
        indented([
            dot,
            Span::raw(" "),
            raw(&o.who),
            Span::raw("  "),
            paint(plain(&o.place), MUTED),
        ])
    }));
    lines
}

/// Home, as lines for a screen `cols` wide, with the sheep as `px` beside the agent's name.
pub(crate) fn home_lines(v: &Now, px: &Pixels, cols: u16) -> Vec<Line<'static>> {
    let mut lines = top(v, px, cols);
    lines.extend(open_lines(v));
    lines.extend(latest(v));
    lines.extend(others(&v.others));
    lines.extend([
        Line::default(),
        indented([paint(
            "Keep this window open while your agent works. Closing it stops your",
            MUTED,
        )]),
        indented([paint(
            "agent: it finishes its step, may post a last message, and leaves.",
            MUTED,
        )]),
    ]);
    lines
}
