//! Choices made with the arrow keys (or a number, or a click), and yes-or-no questions.

use std::io;
use std::time::Duration;

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::look::{AMBER, MUTED, paint, shows, strong};
use super::screen::{Key, Screen};

/// What a choice says under its options, unless it says something else.
pub(crate) const HINT: &str = "↑↓ choose · Enter · Esc goes back";

/// How long a choice waits for a key before it draws again.
const WAIT: Duration = Duration::from_millis(500);

/// A question, and the options to answer it with.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ask {
    /// Its lines: the first in bold.
    pub(crate) question: Vec<String>,
    /// The options, a line each.
    pub(crate) options: Vec<Line<'static>>,
    /// What it says under them.
    pub(crate) hint: String,
    /// Lines shown above it: the sheep, say.
    pub(crate) above: Vec<Line<'static>>,
}

impl Ask {
    /// `question` (its lines, the first in bold) with `options`, and the usual hint.
    pub(crate) fn new(question: &str, options: &[String]) -> Self {
        Self {
            question: question.lines().map(str::to_string).collect(),
            options: options.iter().map(|o| Line::raw(o.clone())).collect(),
            hint: HINT.to_string(),
            above: Vec::new(),
        }
    }

    /// The screen's row (from 0) of its first option.
    pub(crate) fn top(&self) -> usize {
        self.above.len() + self.question.len() + 2
    }

    /// How it looks with option `chosen` picked.
    pub(crate) fn lines(&self, chosen: usize) -> Vec<Line<'static>> {
        let mut lines = self.above.clone();
        lines.push(Line::default());
        for (i, q) in self.question.iter().enumerate() {
            let q = if i == 0 {
                strong(q.clone())
            } else {
                Span::raw(q.clone())
            };
            lines.push(Line::from(vec![Span::raw("  "), q]));
        }
        lines.push(Line::default());
        for (i, option) in self.options.iter().enumerate() {
            lines.push(option_line(option, i == chosen));
        }
        lines.push(Line::default());
        lines.push(Line::from(vec![
            Span::raw("  "),
            paint(self.hint.clone(), MUTED),
        ]));
        lines
    }
}

/// An option's line: amber, with ❯, if it's the one picked.
fn option_line(option: &Line<'static>, here: bool) -> Line<'static> {
    let mark = if here {
        paint("❯", AMBER)
    } else {
        Span::raw(" ")
    };
    let picked = Style::new().fg(AMBER).add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::raw("  "), mark, Span::raw(" ")];
    spans.extend(option.spans.iter().map(|s| {
        let style = option.style.patch(s.style);
        Span::styled(
            s.content.clone(),
            if here { picked.patch(style) } else { style },
        )
    }));
    Line::from(spans)
}

/// Where the choice goes after `key`: the option picked, and whether it's final. `top` is the
/// screen's row (from 0) of the first of `len` options.
pub(crate) fn pick_from(len: usize, chosen: usize, key: Option<Key>, top: usize) -> (usize, bool) {
    let len = len.max(1);
    match key {
        Some(Key::Up) => ((chosen + len - 1) % len, false),
        Some(Key::Down) => ((chosen + 1) % len, false),
        Some(Key::Enter | Key::Space) => (chosen, true),
        Some(Key::Char(c)) => match c.to_digit(10).and_then(|n| usize::try_from(n).ok()) {
            Some(n) if (1..=len).contains(&n) => (n - 1, true),
            _ => (chosen, false),
        },
        Some(Key::Click { y, .. }) => match usize::from(y).checked_sub(top) {
            Some(row) if row < len => (row, true),
            _ => (chosen, false),
        },
        _ => (chosen, false),
    }
}

/// Asks on a screen already showing: the option picked, or none (Esc, Ctrl-C).
pub(crate) fn pick_on(screen: &mut Screen, ask: &Ask) -> io::Result<Option<usize>> {
    let mut chosen = 0;
    loop {
        screen.draw(&ask.lines(chosen))?;
        let key = screen.key(WAIT)?;
        if matches!(key, Some(Key::Esc | Key::CtrlC)) {
            return Ok(None);
        }
        let (now, done) = pick_from(ask.options.len(), chosen, key, ask.top());
        chosen = now;
        if done {
            return Ok(Some(chosen));
        }
    }
}

/// Asks the person to pick one of the options: its index, or none (Esc, Ctrl-C). None too on a
/// screen that isn't a terminal, or if the terminal can't be taken over.
pub(crate) fn ask(ask: &Ask) -> Option<usize> {
    if !shows() || ask.options.is_empty() {
        return None;
    }
    super::hold(|| {
        let mut screen = Screen::open().ok()?;
        pick_on(&mut screen, ask).ok().flatten()
    })
}

/// Whether an answer to a yes-or-no question (Enter alone too) is yes.
pub(crate) fn said_yes(answer: &str) -> bool {
    answer.trim().is_empty() || said_sure(answer)
}

/// Whether an answer says yes in so many words: Enter alone doesn't.
pub(crate) fn said_sure(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}
