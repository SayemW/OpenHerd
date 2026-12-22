//! The sheep: the site's logo, and its grazing, moment by moment as on the site.

use ratatui::style::{Color, Modifier};
use ratatui::text::{Line, Span};

use super::{BARE, FULL, PLAIN};
use crate::ui::colors::Look;
use crate::ui::look::WOOL;
use crate::ui::sheep::{COLS, Graze, LINES, standing};

/// The logo, in characters.
const LOGO: [&str; LINES] = [
    "......WWWW..WWWW....",
    "...WWWWWWWWWWWWWWW..",
    ".WWWWWWWWWWWWFWWWFF.",
    ".WWWWWWWWFFFFFFFFFFF",
    ".WWWWWWWWFFFFFWFFFWF",
    "WWWWWWWWWWWFFFFFFFFF",
    ".WWWWWWWWWWWWWW.....",
    "....FF.......FF.....",
];

/// The site's logo is 16 by 13 pixels, and square ones.
const SITE: f64 = 16.0 / 13.0;

/// A picture's rows, by its colors: `W` wool, `F` face, `G` grass, `T` its tips, `.` nothing.
fn rows(lines: &[Line<'static>]) -> Vec<String> {
    let letter = |s: &Span<'static>| match s.style.bg {
        None => '.',
        Some(WOOL) => 'W',
        Some(Color::Rgb(0x49, 0x45, 0x8d)) => 'F',
        Some(Color::Rgb(0x2f, 0xbf, 0x62)) => 'G',
        Some(_) => 'T',
    };
    let row = |l: &Line<'static>| l.spans.iter().map(letter).collect();
    lines.iter().map(row).collect()
}

#[test]
fn standing_still_it_is_the_logo() {
    assert_eq!(rows(&standing(FULL)), LOGO);
}

#[test]
fn it_has_the_shape_of_the_sites_logo() {
    // A terminal's character is twice as tall as it's wide, or a little more: in Mac Terminal
    // 7 by 15. In either the sheep is as wide for its height as on the site: not squeezed.
    let count = |n: usize| f64::from(u32::try_from(n).unwrap());
    for (wide, tall) in [(1.0, 2.0), (7.0, 15.0)] {
        let shape = count(COLS) * wide / (count(LINES) * tall);
        assert!((shape / SITE - 1.0).abs() < 0.06, "{shape} for {SITE}");
    }
    // It fills all of that: no empty column or row.
    let drawn = rows(&standing(FULL));
    assert!(drawn.iter().all(|r| r.contains(['W', 'F'])));
    for edge in [0, COLS - 1] {
        assert!(drawn.iter().any(|r| r.as_bytes()[edge] != b'.'));
    }
}

#[test]
fn no_font_draws_any_of_it() {
    // Block characters leave gaps between lines, as in Mac Terminal: every pixel is a space.
    let mut graze = Graze::new(FULL);
    for _ in 0..60 {
        for line in graze.next(true) {
            assert_eq!(line.to_string(), " ".repeat(COLS));
        }
    }
}

#[test]
fn it_lowers_its_head_grabs_a_tuft_chews_and_blinks() {
    let mut graze = Graze::new(FULL);
    let moments: Vec<Vec<String>> = (0..27).map(|_| rows(&graze.next(true))).collect();
    // Its head goes down in front of the grass, and comes up with a tuft in its mouth.
    assert_eq!(
        moments[5][4..],
        [
            ".WWWWWWWWWWWWFWWWFFW",
            "WWWWWWWWWFFFFFFFFFFF",
            ".WWWWWWWWFFFFFWTFTWF",
            "....FF.....FFFFGTGTT",
        ]
    );
    assert_eq!(moments[9][..6], LOGO[..6]);
    assert_eq!(moments[9][6], ".WWWWWWWWWWWWWWT..GG");
    // Then the tuft sways as it chews, and is gone.
    assert_eq!(moments[10][6], ".WWWWWWWWWWWWWWT.GG.");
    assert_eq!(moments[20][6], ".WWWWWWWWWWWWWWT....");
    // It blinks, and the grass goes.
    assert_eq!(moments[21][4], ".WWWWWWWWFFFFFFFFFFF");
    assert_eq!(moments[26], LOGO);
}

#[test]
fn it_rests_between_grazes_and_stands_still_when_its_agent_stops() {
    let mut graze = Graze::new(FULL);
    let logo = standing(FULL);
    for _ in 0..27 {
        graze.next(true);
    }
    // Fourteen moments of rest.
    for _ in 0..14 {
        assert_eq!(graze.next(true), logo);
    }
    // Then again: the first moment changes nothing yet, the second grows grass.
    assert_eq!(graze.next(true), logo);
    assert_ne!(graze.next(true), logo);
    assert_eq!(graze.next(false), logo);
}

/// What a terminal without colors shows of the sheep: `#` for reverse video, else the character.
fn uncolored(lines: &[Line<'static>]) -> Vec<String> {
    let shown = |s: &Span<'static>| {
        if s.style.add_modifier.contains(Modifier::REVERSED) {
            "#".repeat(s.width())
        } else {
            s.content.to_string()
        }
    };
    let row = |l: &Line<'static>| BARE.line(l).spans.iter().map(shown).collect();
    lines.iter().map(row).collect()
}

#[test]
fn without_colors_its_wool_and_face_are_two_greys() {
    assert_eq!(
        uncolored(&standing(BARE)),
        [
            "      ####  ####    ",
            "   ###############  ",
            " ############▒###▒▒ ",
            " ########▒▒▒▒▒▒▒▒▒▒▒",
            " ########▒▒▒▒▒#▒▒▒#▒",
            "###########▒▒▒▒▒▒▒▒▒",
            " ##############     ",
            "    ▒▒       ▒▒     ",
        ]
    );
    // On a light background too, the wool is the paler one.
    let light = Look {
        light: true,
        ..BARE
    };
    assert_eq!(uncolored(&standing(light))[4], " ░░░░░░░░#####░###░#");
    let mut graze = Graze::new(BARE);
    assert!((0..20).any(|_| uncolored(&graze.next(true))[7].contains('░')));
}

#[test]
fn where_it_isnt_a_terminal_nothing_colors_it() {
    for line in standing(PLAIN) {
        assert_eq!(PLAIN.ansi(&line).trim(), "");
    }
}
