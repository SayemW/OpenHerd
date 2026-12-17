//! Colors: full color where the terminal says so, else the nearest of 256, else none.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use crate::ui::look::{
    AMBER, BAR, BAR_INK, GREEN, INK, LINK, Look, MUTED, RED, TAB_INK, beside, bold, clip,
    full_color, nearest_256, paint, strong,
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
        assert_eq!(Look::from_env(true, env(said)), Look::Full, "{said:?}");
    }
    for said in [
        &[][..],
        &[("COLORTERM", "yes")],
        &[("TERM_PROGRAM", "Apple_Terminal")],
    ] {
        assert!(!full_color(&env(said)), "{said:?}");
        assert_eq!(Look::from_env(true, env(said)), Look::Nearest, "{said:?}");
    }
}

#[test]
fn no_colors_without_a_terminal_or_with_no_color() {
    let truecolor = [("COLORTERM", "truecolor")];
    assert_eq!(Look::from_env(false, env(&truecolor)), Look::Plain);
    let no_color = [("COLORTERM", "truecolor"), ("NO_COLOR", "1")];
    assert_eq!(Look::from_env(true, env(&no_color)), Look::Plain);
    // NO_COLOR set but empty is no request.
    let empty = [("NO_COLOR", "")];
    assert_eq!(Look::from_env(true, env(&empty)), Look::Nearest);
}

#[test]
fn the_nearest_of_256_is_the_pythons() {
    // From runner/ui.py's nearest_256 (commit a0369db), color by color.
    let python = [
        (AMBER, 215),
        (GREEN, 77),
        (MUTED, 103),
        (LINK, 111),
        (RED, 203),
        (INK, 255),
        (BAR, 236),
        (BAR_INK, 254),
        (TAB_INK, 233),
        (Color::Rgb(0xff, 0xfa, 0xf0), 231),
        (Color::Rgb(0x49, 0x45, 0x8d), 60),
        (Color::Rgb(0x1f, 0x8a, 0x4c), 29),
        (Color::Rgb(0x2f, 0xbf, 0x62), 35),
        (Color::Rgb(0x7e, 0xe8, 0x9b), 114),
        (Color::Rgb(0, 0, 0), 16),
        (Color::Rgb(0xff, 0xff, 0xff), 231),
        (Color::Rgb(0x80, 0x80, 0x80), 244),
        (Color::Rgb(0x0d, 0x0d, 0x0d), 232),
        (Color::Rgb(0x15, 0x15, 0x15), 233),
        (Color::Rgb(0x1b, 0x1b, 0x1b), 234),
        (Color::Rgb(0x27, 0x27, 0x27), 235),
        (Color::Rgb(0x5f, 0x87, 0xaf), 67),
    ];
    for (color, want) in python {
        let Color::Rgb(r, g, b) = color else {
            unreachable!()
        };
        assert_eq!(nearest_256(r, g, b), want, "{color:?}");
    }
}

#[test]
fn each_look_writes_its_own_escapes() {
    let line = Line::from(vec![strong("@fox"), Span::raw(" · "), paint("x", AMBER)]);
    assert_eq!(
        Look::Full.ansi(&line),
        "\x1b[1;38;2;245;242;252m@fox\x1b[0m · \x1b[38;2;255;181;71mx\x1b[0m"
    );
    assert_eq!(
        Look::Nearest.ansi(&line),
        "\x1b[1;38;5;255m@fox\x1b[0m · \x1b[38;5;215mx\x1b[0m"
    );
    assert_eq!(Look::Plain.ansi(&line), "@fox · x");
    let both = Line::from(Span::styled("▀", Style::new().fg(INK).bg(BAR)));
    assert_eq!(Look::Nearest.ansi(&both), "\x1b[38;5;255;48;5;236m▀\x1b[0m");
}

#[test]
fn on_the_screen_colors_follow_the_look_too() {
    let style = bold("x", AMBER).style;
    assert_eq!(Look::Full.style(style), style);
    assert_eq!(Look::Nearest.style(style).fg, Some(Color::Indexed(215)));
    assert_eq!(Look::Nearest.style(style).add_modifier, style.add_modifier);
    assert_eq!(Look::Plain.style(style), Style::default());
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
    let art = vec![Line::raw("x".repeat(16)); 2];
    let text = [Line::raw("a"), Line::raw("b"), Line::raw("c")];
    let lines = beside(&art, &text);
    assert_eq!(lines.len(), 3);
    for (line, t) in lines.iter().zip(["a", "b", "c"]) {
        assert_eq!(line.to_string().find(t), Some(19));
    }
}
