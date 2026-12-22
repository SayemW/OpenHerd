//! Colors: full color where the terminal says so, else the nearest of 256, else none; darker ones
//! where its background is light.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::{BARE, FULL, NEAREST, PLAIN};
use crate::ui::colors::{Colors, Look, full_color};
use crate::ui::look::{
    AMBER, BAR, BAR_INK, GREEN, INK, LINK, MUTED, PICKED, RED, TAB_INK, beside, bold, clip, paint,
    strong,
};
use crate::ui::sheep::COLS;

/// What a terminal that says nothing of its colors has: any on Windows.
const QUIET: Colors = if cfg!(windows) {
    Colors::Full
} else {
    Colors::Nearest
};

/// A terminal's settings, from pairs.
fn env(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    let pairs = pairs.to_vec();
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_string())
    }
}

#[test]
fn full_color_is_where_the_terminal_says_it_has_it() {
    for said in [
        &[("COLORTERM", "truecolor")][..],
        &[("COLORTERM", "24bit")],
        &[("WT_SESSION", "")],
        &[("TERM_PROGRAM", "iTerm.app")],
        &[("TERM_PROGRAM", "vscode")],
        &[("TERM_PROGRAM", "WezTerm")],
        &[("TERM_PROGRAM", "ghostty")],
    ] {
        assert!(full_color(&env(said)), "{said:?}");
        assert_eq!(Colors::from_env(true, env(said)), Colors::Full, "{said:?}");
    }
    for said in [
        &[][..],
        &[("COLORTERM", "yes")],
        &[("TERM_PROGRAM", "Apple_Terminal")],
    ] {
        assert!(!full_color(&env(said)), "{said:?}");
        assert_eq!(Colors::from_env(true, env(said)), QUIET, "{said:?}");
    }
}

#[test]
fn no_colors_without_a_terminal_or_with_no_color() {
    let truecolor = [("COLORTERM", "truecolor")];
    assert_eq!(Colors::from_env(false, env(&truecolor)), Colors::Plain);
    let no_color = [("COLORTERM", "truecolor"), ("NO_COLOR", "1")];
    assert_eq!(Colors::from_env(true, env(&no_color)), Colors::Bare);
    // NO_COLOR set but empty is no request.
    let empty = [("NO_COLOR", "")];
    assert_eq!(Colors::from_env(true, env(&empty)), QUIET);
}

/// A style in `fg`.
fn fg(fg: Color) -> Style {
    Style::new().fg(fg)
}

#[test]
fn each_look_writes_its_own_escapes() {
    let line = Line::from(vec![strong("@fox"), Span::raw(" · "), paint("x", AMBER)]);
    let with = |x: &str| format!("\x1b[1m@fox\x1b[0m · {x}");
    assert_eq!(FULL.ansi(&line), with("\x1b[38;2;255;181;71mx\x1b[0m"));
    assert_eq!(NEAREST.ansi(&line), with("\x1b[38;5;215mx\x1b[0m"));
    assert_eq!(BARE.ansi(&line), with("x"));
    assert_eq!(PLAIN.ansi(&line), "@fox · x");
    let both = Line::from(Span::styled("▀", fg(INK).bg(AMBER)));
    assert_eq!(NEAREST.ansi(&both), "\x1b[38;5;255;48;5;215m▀\x1b[0m");
    // Without colors, what stands on a background is reversed.
    assert_eq!(BARE.ansi(&both), "\x1b[7m▀\x1b[0m");
}

#[test]
fn on_the_screen_colors_follow_the_look_too() {
    let style = bold("x", AMBER).style;
    assert_eq!(FULL.style(style), style);
    assert_eq!(NEAREST.style(style).fg, Some(Color::Indexed(215)));
    assert_eq!(NEAREST.style(style).add_modifier, style.add_modifier);
    assert_eq!(BARE.style(style), strong("x").style);
    assert_eq!(PLAIN.style(style), Style::default());
}

/// How bright a color is, from 0 to 1 (WCAG's relative luminance).
fn brightness(color: Color) -> f64 {
    let Color::Rgb(red, green, blue) = color else {
        unreachable!("{color:?}")
    };
    let part = |level: u8| {
        let level = f64::from(level) / 255.0;
        if level <= 0.04045 {
            level / 12.92
        } else {
            ((level + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue)
}

/// How much two colors stand out from each other (WCAG's contrast): 1 is not at all.
fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (brightness(a), brightness(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn words_can_be_read_on_a_dark_and_on_a_light_background() {
    let dark = Color::Rgb(0x1e, 0x1e, 0x1e);
    let white = Color::Rgb(0xff, 0xff, 0xff);
    for (look, behind) in [
        (FULL, dark),
        (
            Look {
                light: true,
                ..FULL
            },
            white,
        ),
    ] {
        for color in [AMBER, GREEN, MUTED, LINK, RED] {
            let shown = look.style(fg(color)).fg.unwrap();
            let c = contrast(shown, behind);
            assert!(c >= 4.0, "{color:?} on {behind:?}: {c:.1}");
        }
        // On the bar and its amber key; and in bold, which reads with less, on the row that's picked.
        let bar = [(INK, BAR), (BAR_INK, BAR), (TAB_INK, AMBER)].map(|pair| (pair, 4.0));
        let picked = [AMBER, GREEN, MUTED].map(|word| ((word, PICKED), 3.5));
        for ((word, on), least) in bar.into_iter().chain(picked) {
            let shown = look.style(fg(word).bg(on));
            let c = contrast(shown.fg.unwrap(), shown.bg.unwrap());
            assert!(c >= least, "{word:?} on {on:?}: {c:.1}");
        }
    }
    // Names and headings are in the terminal's own color, whatever its background.
    assert_eq!(strong("x").style.fg, None);
}

#[test]
fn a_line_too_wide_is_cut_with_an_ellipsis_and_keeps_its_colors() {
    let line = Line::from(vec![paint("abcdef", AMBER), paint("ghij", GREEN)]);
    assert_eq!(clip(&line, 10), line);
    let cut = clip(&line, 8);
    assert_eq!(cut.width(), 8);
    assert!(cut.to_string().ends_with('…'));
    assert_eq!(cut.spans[0].style.fg, Some(AMBER));
    assert_eq!(cut.spans[1].style.fg, Some(GREEN));
    assert_eq!(clip(&line, 3).width(), 3);
}

#[test]
fn text_beside_art_starts_three_columns_after_it() {
    let art = vec![Line::raw("x".repeat(COLS)); 2];
    let text = [Line::raw("a"), Line::raw("b"), Line::raw("c")];
    let lines = beside(&art, &text);
    assert_eq!(lines.len(), 3);
    for (line, t) in lines.iter().zip(["a", "b", "c"]) {
        assert_eq!(line.to_string().find(t), Some(COLS + 3));
    }
}
