//! Colors and lines of text. The site's colors: amber for what's the person's to act on, green
//! for working, a muted grey for the rest. How a terminal shows them: [`Look`](super::colors::Look).
//!
//! A line is ratatui's [`Line`], made of colored pieces ([`Span`]): drawn on the screen, or
//! written out with escapes for the checklist and the banner.

use std::io::IsTerminal;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use super::sheep::COLS;

/// What's the person's to act on.
pub(crate) const AMBER: Color = Color::Rgb(0xff, 0xb5, 0x47);
/// Working, and done.
pub(crate) const GREEN: Color = Color::Rgb(0x3f, 0xd4, 0x73);
/// Everything else.
pub(crate) const MUTED: Color = Color::Rgb(0x98, 0x91, 0xae);
/// A link.
pub(crate) const LINK: Color = Color::Rgb(0x93, 0xb6, 0xff);
/// What went wrong.
pub(crate) const RED: Color = Color::Rgb(0xf2, 0x3f, 0x43);
/// The sheep's wool.
pub(crate) const WOOL: Color = Color::Rgb(0xff, 0xfa, 0xf0);
/// Bold words where the background is the runner's own.
pub(crate) const INK: Color = Color::Rgb(0xf5, 0xf2, 0xfc);
/// The bar at the bottom.
pub(crate) const BAR: Color = Color::Rgb(0x2b, 0x27, 0x3d);
/// Behind the row that's picked in the list.
pub(crate) const PICKED: Color = Color::Rgb(0x35, 0x2f, 0x4e);
/// The line between the list and the rest.
pub(crate) const RULE: Color = Color::Rgb(0x4a, 0x44, 0x62);
/// The words on the bottom bar.
pub(crate) const BAR_INK: Color = Color::Rgb(0xdc, 0xd7, 0xea);
/// The words of a key to press, on amber.
pub(crate) const TAB_INK: Color = Color::Rgb(0x23, 0x15, 0x03);

/// Whether this is a terminal a person looks at.
pub(crate) fn shows() -> bool {
    std::io::stdout().is_terminal()
        && std::io::stdin().is_terminal()
        && std::env::var_os("TERM").is_none_or(|t| t != "dumb")
}

/// The marks the checklist draws.
#[derive(Debug)]
pub(crate) struct Marks {
    /// Done, or good.
    pub(crate) tick: &'static str,
    /// Not done, or wrong.
    pub(crate) cross: &'static str,
    /// The spinner's frames, and last what it shows once it's over (never, here).
    pub(crate) spinner: &'static [&'static str],
}

/// This terminal's marks. On Windows, an older console's fonts lack the usual ones: only Windows
/// Terminal, which says it's there, is known to have them (the console crate tells so too).
pub(crate) fn marks() -> &'static Marks {
    const USUAL: Marks = Marks {
        tick: "✓",
        cross: "✗",
        spinner: &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "],
    };
    const PLAIN: Marks = Marks {
        tick: "√",
        cross: "×",
        spinner: &["|", "/", "-", "\\", " "],
    };
    if cfg!(windows) && std::env::var_os("WT_SESSION").is_none() {
        &PLAIN
    } else {
        &USUAL
    }
}

/// `text` in a color.
pub(crate) fn paint(text: impl Into<String>, fg: Color) -> Span<'static> {
    Span::styled(text.into(), Style::new().fg(fg))
}

/// `text` in bold, in a color.
pub(crate) fn bold(text: impl Into<String>, fg: Color) -> Span<'static> {
    Span::styled(
        text.into(),
        Style::new().fg(fg).add_modifier(Modifier::BOLD),
    )
}

/// `text` in bold, in the terminal's own color, which its background never hides: a name, a
/// heading.
pub(crate) fn strong(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::new().add_modifier(Modifier::BOLD))
}

/// `line` cut to `cols` columns, colors kept, with … where it was cut.
pub(crate) fn clip(line: &Line<'static>, cols: usize) -> Line<'static> {
    if line.width() <= cols {
        return line.clone();
    }
    let room = cols.saturating_sub(1);
    let (mut seen, mut spans, mut last) = (0, Vec::new(), line.style);
    for span in &line.spans {
        let style = line.style.patch(span.style);
        let mut kept = String::new();
        let mut full = false;
        for c in span.content.chars() {
            let w = c.width().unwrap_or(0);
            full = seen + w > room;
            if full {
                break;
            }
            kept.push(c);
            seen += w;
        }
        spans.push(Span::styled(kept, style));
        last = style;
        if full {
            break;
        }
    }
    spans.push(Span::styled("…", last));
    Line::from(spans)
}

/// Lines of `text` to the right of `art` (the sheep), three columns apart.
pub(crate) fn beside(art: &[Line<'static>], text: &[Line<'static>]) -> Vec<Line<'static>> {
    let rows = art.len().max(text.len());
    (0..rows)
        .map(|i| {
            let mut row = art
                .get(i)
                .map_or_else(|| vec![Span::raw(" ".repeat(COLS))], spans);
            row.push(Span::raw("   "));
            row.extend(text.get(i).map_or_default(spans));
            Line::from(row)
        })
        .collect()
}

/// The pieces of `line`, each with the line's own style under its own.
pub(crate) fn spans(line: &Line<'static>) -> Vec<Span<'static>> {
    line.spans
        .iter()
        .map(|s| Span::styled(s.content.clone(), line.style.patch(s.style)))
        .collect()
}
