//! What this terminal shows of our colors: any color where it says it can (Windows, iTerm, VS
//! Code…), else the nearest of the 256 every terminal has, and darker ones where its background
//! is light. With `NO_COLOR`, bold and reverse video alone. Nothing where it isn't a terminal.

use std::sync::LazyLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use terminal_colorsaurus::{QueryOptions, ThemeMode, theme_mode};

use super::look::{
    AMBER, BAR, BAR_INK, GREEN, INK, LINK, MUTED, PICKED, RED, RULE, WOOL, shows, spans,
};

/// The colors a terminal has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Colors {
    /// It isn't a terminal: no escapes at all.
    Plain,
    /// `NO_COLOR`: bold and reverse video, no colors.
    Bare,
    /// The xterm-256 colors.
    Nearest,
    /// Any color (24-bit).
    Full,
}

/// How this terminal shows colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    /// The colors it has.
    pub(crate) colors: Colors,
    /// Whether its background is light.
    pub(crate) light: bool,
}

/// Whether the terminal reads escapes as colors. On Windows this turns that on, where the
/// console can (Windows Terminal already does).
#[cfg(windows)]
fn escapes() -> bool {
    anstyle_query::windows::enable_ansi_colors().unwrap_or(false)
}

/// Whether the terminal reads escapes as colors: on macOS and Linux, terminals do.
#[cfg(not(windows))]
fn escapes() -> bool {
    true
}

/// Whether the terminal's background is light: it's asked, as bat and delta do. One that doesn't
/// say is taken to be dark.
fn light() -> bool {
    theme_mode(QueryOptions::default()).is_ok_and(|mode| mode == ThemeMode::Light)
}

impl Look {
    /// How this terminal shows colors, found out once.
    pub(crate) fn here() -> Self {
        static HERE: LazyLock<Look> = LazyLock::new(|| {
            let colors = Colors::from_env(shows() && escapes(), |name| std::env::var(name).ok());
            Look {
                colors,
                light: colors != Colors::Plain && light(),
            }
        });
        *HERE
    }

    /// `style` as this terminal shows it.
    pub(crate) fn style(self, style: Style) -> Style {
        match self.colors {
            Colors::Plain => Style::default(),
            Colors::Bare => bare(style),
            Colors::Nearest | Colors::Full => Style {
                fg: style.fg.or(self.dark_bold(style)).map(|c| self.color(c)),
                // Amber behind words stays: they're dark.
                bg: style
                    .bg
                    .map(|c| self.near(if c == AMBER { c } else { self.lit(c) })),
                ..style
            },
        }
    }

    /// The color of bold words with none of their own on a light background, where a terminal may
    /// show bold as brighter, so paler (Windows Terminal does).
    fn dark_bold(self, style: Style) -> Option<Color> {
        let bold = style.add_modifier.contains(Modifier::BOLD) && style.bg.is_none();
        (self.light && bold).then_some(INK)
    }

    /// A color of words, or of the sheep, as this terminal shows it.
    fn color(self, c: Color) -> Color {
        self.near(self.lit(c))
    }

    /// `c`, or what stands for it on a light background.
    fn lit(self, c: Color) -> Color {
        if self.light { on_light(c) } else { c }
    }

    /// `c`, or the nearest of the 256 colors where that's all there is.
    fn near(self, c: Color) -> Color {
        match (self.colors, c) {
            (Colors::Nearest, Color::Rgb(r, g, b)) => {
                Color::Indexed(anstyle_lossy::rgb_to_xterm((r, g, b).into()).0)
            }
            _ => c,
        }
    }

    /// A color of a program that runs here, an agent's app, as this terminal shows it.
    pub(crate) fn theirs(self, c: Color) -> Color {
        match self.colors {
            Colors::Plain | Colors::Bare => Color::Reset,
            Colors::Nearest | Colors::Full => self.near(c),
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
            match escape(self.style(line.style.patch(span.style))) {
                Some(on) => out.extend([on.as_str(), &span.content, "\x1b[0m"]),
                None => out.push_str(&span.content),
            }
        }
        out
    }
}

impl Colors {
    /// The colors a terminal has: `shows` says whether it is one, `env` reads its settings.
    pub(crate) fn from_env(shows: bool, env: impl Fn(&str) -> Option<String>) -> Self {
        if !shows {
            Self::Plain
        } else if env("NO_COLOR").is_some_and(|v| !v.is_empty()) {
            Self::Bare
        } else if cfg!(windows) || full_color(&env) {
            // On Windows, a console that reads escapes shows any color.
            Self::Full
        } else {
            Self::Nearest
        }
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

/// `style` without colors: what has a background of its own is in reverse video, but for the
/// bottom bar, so that the key in it stands out.
fn bare(style: Style) -> Style {
    let behind = style.bg.is_some_and(|c| c != BAR);
    let style = Style {
        fg: None,
        bg: None,
        ..style
    };
    if behind {
        style.add_modifier(Modifier::REVERSED)
    } else {
        style
    }
}

/// What stands for a color on a light background: the site's light colors.
fn on_light(c: Color) -> Color {
    match c {
        AMBER => Color::Rgb(0x9a, 0x61, 0x00),
        GREEN => Color::Rgb(0x1f, 0x8a, 0x4c),
        MUTED => Color::Rgb(0x5f, 0x59, 0x73),
        LINK => Color::Rgb(0x3a, 0x56, 0xd4),
        RED => Color::Rgb(0xda, 0x37, 0x3c),
        INK => Color::Rgb(0x0d, 0x0b, 0x14),
        BAR => Color::Rgb(0xdc, 0xd7, 0xe8),
        PICKED => Color::Rgb(0xea, 0xe6, 0xf6),
        RULE => Color::Rgb(0xbd, 0xb6, 0xcc),
        BAR_INK => Color::Rgb(0x2e, 0x2a, 0x3c),
        WOOL => Color::Rgb(0xd6, 0xd2, 0xca),
        _ => c,
    }
}

/// The escape that turns `style` on, if it has anything to turn on.
fn escape(style: Style) -> Option<String> {
    let mut parts = Vec::new();
    for (effect, code) in [(Modifier::BOLD, "1"), (Modifier::REVERSED, "7")] {
        if style.add_modifier.contains(effect) {
            parts.push(code.to_string());
        }
    }
    for (layer, color) in [(38, style.fg), (48, style.bg)] {
        match color {
            Some(Color::Rgb(r, g, b)) => parts.push(format!("{layer};2;{r};{g};{b}")),
            Some(Color::Indexed(n)) => parts.push(format!("{layer};5;{n}")),
            _ => {}
        }
    }
    (!parts.is_empty()).then(|| format!("\x1b[{}m", parts.join(";")))
}
