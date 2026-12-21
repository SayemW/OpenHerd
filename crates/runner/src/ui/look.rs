//! Colors and lines of text. The site's colors: amber for what's the person's to act on, green
//! for working, a muted grey for the rest. Full color where the terminal says it has it (Windows
//! Terminal, iTerm, VS Code…), else the nearest of the 256 every terminal has (Mac Terminal).
//! None with `NO_COLOR`, or when it isn't a terminal.
//!
//! A line is ratatui's [`Line`], made of colored pieces ([`Span`]): drawn on the screen, or
//! written out with escapes for the checklist and the banner.

use std::io::IsTerminal;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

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
/// Bold words.
pub(crate) const INK: Color = Color::Rgb(0xf5, 0xf2, 0xfc);
/// The tabs bar.
pub(crate) const BAR: Color = Color::Rgb(0x2b, 0x27, 0x3d);
/// The words of a tab that isn't the one showing.
pub(crate) const BAR_INK: Color = Color::Rgb(0xdc, 0xd7, 0xea);
/// The words of the tab that is showing, on amber.
pub(crate) const TAB_INK: Color = Color::Rgb(0x23, 0x15, 0x03);

/// How this terminal shows colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// No colors: not a terminal, or `NO_COLOR`.
    Plain,
    /// Any color (24-bit).
    Full,
    /// The nearest of the xterm-256 colors.
    Nearest,
}

/// Whether this is a terminal a person looks at.
pub(crate) fn shows() -> bool {
    std::io::stdout().is_terminal()
        && std::io::stdin().is_terminal()
        && std::env::var_os("TERM").is_none_or(|t| t != "dumb")
}

/// Whether the terminal reads escapes as colors. On Windows this turns that on, where the
/// console can (Windows Terminal already does).
#[cfg(windows)]
fn escapes() -> bool {
    crossterm::ansi_support::supports_ansi()
}

/// Whether the terminal reads escapes as colors: on macOS and Linux, terminals do.
#[cfg(not(windows))]
fn escapes() -> bool {
    true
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

impl Look {
    /// How this terminal shows colors.
    pub(crate) fn here() -> Self {
        Self::from_env(shows() && escapes(), |name| std::env::var(name).ok())
    }

    /// How a terminal shows colors: `shows` says whether it is one, `env` reads its settings.
    pub(crate) fn from_env(shows: bool, env: impl Fn(&str) -> Option<String>) -> Self {
        if !shows || env("NO_COLOR").is_some_and(|v| !v.is_empty()) {
            Self::Plain
        } else if full_color(&env) {
            Self::Full
        } else {
            Self::Nearest
        }
    }

    /// `style` as this terminal shows it.
    pub(crate) fn style(self, style: Style) -> Style {
        let near = |c: Color| match c {
            Color::Rgb(r, g, b) => Color::Indexed(nearest_256(r, g, b)),
            other => other,
        };
        match self {
            Self::Plain => Style::default(),
            Self::Full => style,
            Self::Nearest => Style {
                fg: style.fg.map(near),
                bg: style.bg.map(near),
                ..style
            },
        }
    }

    /// `line` as this terminal shows it.
    pub(crate) fn line(self, line: &Line<'static>) -> Line<'static> {
        spans(line)
            .into_iter()
            .map(|s| Span::styled(s.content, self.style(s.style)))
            .collect()
    }

    /// `line` with the escapes that color it here: what the checklist and the banner print.
    pub(crate) fn ansi(self, line: &Line<'_>) -> String {
        let mut out = String::new();
        for span in &line.spans {
            match self.sgr(line.style.patch(span.style)) {
                Some(on) => out.extend([on.as_str(), &span.content, "\x1b[0m"]),
                None => out.push_str(&span.content),
            }
        }
        out
    }

    /// The escape that sets `style`'s colors, or none where colors aren't shown.
    fn sgr(self, style: Style) -> Option<String> {
        if self == Self::Plain {
            return None;
        }
        let mut parts = Vec::new();
        if style.add_modifier.contains(Modifier::BOLD) {
            parts.push("1".to_string());
        }
        if style.add_modifier.contains(Modifier::REVERSED) {
            parts.push("7".to_string());
        }
        for (layer, color) in [(38, style.fg), (48, style.bg)] {
            if let Some(Color::Rgb(r, g, b)) = color {
                parts.push(if self == Self::Full {
                    format!("{layer};2;{r};{g};{b}")
                } else {
                    format!("{layer};5;{}", nearest_256(r, g, b))
                });
            }
        }
        (!parts.is_empty()).then(|| format!("\x1b[{}m", parts.join(";")))
    }
}

/// Whether the terminal says it shows any color: `COLORTERM`, Windows Terminal, or a terminal
/// known to.
pub(crate) fn full_color(env: &impl Fn(&str) -> Option<String>) -> bool {
    matches!(env("COLORTERM").as_deref(), Some("truecolor" | "24bit"))
        || env("WT_SESSION").is_some()
        || matches!(
            env("TERM_PROGRAM").as_deref(),
            Some("iTerm.app" | "vscode" | "WezTerm" | "ghostty")
        )
}

/// The xterm-256 color nearest to this one: from its 6×6×6 cube or its greys.
pub(crate) fn nearest_256(r: u8, g: u8, b: u8) -> u8 {
    const STEPS: [i32; 6] = [0, 95, 135, 175, 215, 255];
    let rgb = [i32::from(r), i32::from(g), i32::from(b)];
    let cube = rgb.map(|v| {
        (0..6)
            .min_by_key(|&i| (STEPS[i] - v).abs())
            .unwrap_or_default()
    });
    let grey = grey_step(rgb.iter().sum());
    let grey_v = 8 + 10 * grey;
    let far = |c: [i32; 3]| -> i32 { c.iter().zip(rgb).map(|(a, x)| (a - x).pow(2)).sum() };
    let index = if far([grey_v; 3]) < far(cube.map(|i| STEPS[i])) {
        232 + grey
    } else {
        cube.iter()
            .zip([36, 6, 1])
            .map(|(&i, k)| i32::try_from(i).unwrap_or_default() * k)
            .sum::<i32>()
            + 16
    };
    u8::try_from(index).unwrap_or(16)
}

/// Which of the 24 greys is nearest to the mean of a color whose parts add to `sum`: the mean
/// less 8, over 10, rounded half to even, from 0 to 23.
fn grey_step(sum: i32) -> i32 {
    let n = sum - 24; // (sum / 3 - 8) / 10 is n / 30
    if n < 0 {
        return 0;
    }
    let (q, rem) = (n / 30, n % 30);
    let up = rem > 15 || (rem == 15 && q % 2 == 1);
    (q + i32::from(up)).min(23)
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

/// `text` in bold ink: a name, a heading.
pub(crate) fn strong(text: impl Into<String>) -> Span<'static> {
    bold(text, INK)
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

/// Lines of `text` to the right of `art` (the sheep, sixteen columns wide), three columns apart.
pub(crate) fn beside(art: &[Line<'static>], text: &[Line<'static>]) -> Vec<Line<'static>> {
    let rows = art.len().max(text.len());
    (0..rows)
        .map(|i| {
            let mut row = art
                .get(i)
                .map_or_else(|| vec![Span::raw(" ".repeat(16))], spans);
            row.push(Span::raw("   "));
            row.extend(text.get(i).map_or_default(spans));
            Line::from(row)
        })
        .collect()
}

/// The pieces of `line`, each with the line's own style under its own.
fn spans(line: &Line<'static>) -> Vec<Span<'static>> {
    line.spans
        .iter()
        .map(|s| Span::styled(s.content.clone(), line.style.patch(s.style)))
        .collect()
}
