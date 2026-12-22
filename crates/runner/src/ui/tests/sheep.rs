//! The sheep: the site's logo, and its grazing, moment by moment as on the site.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::{BARE, FULL, NEAREST};
use crate::ui::sheep::{Graze, Pixels, art, frame, standing, step, still};

#[test]
fn no_picture_uses_the_upper_half_block() {
    // In Mac Terminal it starts below the top of its line: a gap in the sheep.
    let mut graze = Graze::new(FULL);
    for _ in 0..60 {
        let lines = art(&graze.next(true));
        assert!(lines.iter().all(|l| !l.to_string().contains('▀')));
    }
}

/// The logo, as `crates/web/assets/sheep.js` has it.
const SITE: [&str; 16] = [
    "................",
    "................",
    ".....WWW..WWW...",
    "....WWWWWWWWWW..",
    "..WWWWWWWWWWWW..",
    ".WWWWWWWWWFWWFF.",
    ".WWWWWWFFFFFFFFF",
    ".WWWWWWFFFFWFFWF",
    "WWWWWWWWWFFWFFWF",
    "WWWWWWWWWFFFFFFF",
    ".WWWWWWWWWFFFFF.",
    ".WWWWWWWWWWW....",
    "..WWWWWWWWWF....",
    "...FF.....FF....",
    "...FF.....FF....",
    "................",
];

/// A picture's rows, `.` for no pixel.
fn rows(px: &Pixels) -> Vec<String> {
    px.iter()
        .map(|r| r.iter().map(|c| c.unwrap_or('.')).collect())
        .collect()
}

#[test]
fn standing_still_it_is_the_sites_logo() {
    assert_eq!(rows(&frame(&still())), SITE);
}

#[test]
fn it_grazes_the_same_pictures_every_time() {
    // Sixty moments grazing and five still, each picture's letters, summed: the same sum means
    // the same pictures.
    let mut graze = Graze::new(FULL);
    let mut pictures: Vec<Pixels> = (0..60).map(|_| graze.next(true)).collect();
    pictures.extend((0..5).map(|_| graze.next(false)));
    let letters: String = pictures.iter().flat_map(rows).collect();
    assert_eq!(letters.len(), 16_640);
    let sum = letters.chars().zip(0u64..).fold(0u64, |sum, (c, i)| {
        (sum * 31 + u64::from(c) * (i % 7 + 1)) % 1_000_000_007
    });
    assert_eq!(sum, 431_351_259);
}

#[test]
fn it_lowers_its_head_grabs_a_tuft_chews_and_blinks() {
    let mut s = still();
    for t in 0..=6 {
        step(&mut s, t);
    }
    // Head down by three, a tuft in its mouth, grass torn.
    let down = rows(&frame(&s));
    assert_eq!(&down[12], "..WWWWWWWFFFTFFF");
    assert_eq!(&down[15], ".............T.T");
    for t in 7..=21 {
        step(&mut s, t);
    }
    // Head up again, eyes shut.
    let blink = rows(&frame(&s));
    assert_eq!(&blink[7], ".WWWWWWFFFFFFFFF");
    assert_eq!(&blink[8], SITE[8]);
}

#[test]
fn it_rests_between_grazes_and_stands_still_when_its_agent_stops() {
    let mut graze = Graze::new(FULL);
    let logo = frame(&still());
    let first: Vec<Pixels> = (0..27).map(|_| graze.next(true)).collect();
    assert!(first[..26].iter().any(|p| *p != logo));
    // Its last moment is the logo again, then fourteen moments of rest.
    assert_eq!(first[26], logo);
    for _ in 0..14 {
        assert_eq!(graze.next(true), logo);
    }
    // Then again: the first moment changes nothing yet, the second grows grass.
    assert_eq!(graze.next(true), logo);
    assert_ne!(graze.next(true), logo);
    assert_eq!(graze.next(false), logo);
}

#[test]
fn it_is_drawn_with_half_blocks_two_pixels_to_a_character() {
    let lines = standing(FULL);
    assert_eq!(lines.len(), 8);
    for line in &lines {
        assert_eq!(line.width(), 16);
    }
    // Row 0 holds pixel rows 0 and 1: empty.
    assert_eq!(lines[0].to_string(), " ".repeat(16));
    // Pixel (4, 3) is wool with nothing above it: a lower half block in wool.
    let cell = &lines[1].spans[4];
    assert_eq!(cell.content, "▄");
    assert_eq!(cell.style.bg, None);
    // Pixel (10, 10) is face over wool (10, 11): the one above is the background.
    let (face, wool) = (lines[7].spans[3].style.fg, lines[1].spans[4].style.fg);
    let cell = &lines[5].spans[10];
    assert_eq!((cell.style.bg, cell.style.fg), (face, wool));
    // Pixels (1, 8) and (1, 9) are both wool: a space on wool.
    let cell = &lines[4].spans[1];
    assert_eq!((cell.content.as_ref(), cell.style.bg), (" ", wool));
    // The last row (pixels 14 and 15): legs over nothing, so the terminal's own background is
    // drawn over the legs' color.
    let cell = &lines[7].spans[3];
    assert!(cell.style.add_modifier.contains(Modifier::REVERSED));
    assert!(NEAREST.ansi(&lines[7]).contains("\x1b[7;38;5;60m▄"));
    assert_eq!(art(&[[None; 16]; 16]).len(), 8);
}

/// Which half of each character is filled, without colors: `#` both, `^` the upper, `_` the lower.
fn filled(lines: &[Line<'static>]) -> Vec<String> {
    let shown = |s: &Span<'static>| {
        let reversed = s.style.add_modifier.contains(Modifier::REVERSED);
        match (s.content.as_ref(), reversed) {
            (" ", true) => '#',
            ("▄", true) => '^',
            ("▄", false) => '_',
            _ => ' ',
        }
    };
    let shown_as = |l: &Line<'static>| BARE.line(l).spans.iter().map(shown).collect();
    lines.iter().map(shown_as).collect()
}

#[test]
fn without_colors_it_keeps_its_shape_and_eyes() {
    // Every pixel is filled but its eyes: with half blocks alone, it was stripes.
    assert_eq!(
        filled(&standing(BARE)),
        [
            "                ",
            "    _###__###_  ",
            " _############_ ",
            " ##########^##^#",
            "###########_##_#",
            " ###########^^^ ",
            "  ^##^^^^^##    ",
            "   ^^     ^^    ",
        ]
    );
    // It grazes there too.
    let mut graze = Graze::new(BARE);
    let first = graze.next(true);
    assert!((0..20).any(|_| graze.next(true) != first));
}
