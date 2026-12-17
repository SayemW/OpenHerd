//! The sheep: the site's logo, and its grazing, moment by moment as in the Python and the site.

use crate::ui::sheep::{Graze, Pixels, art, frame, standing, step, still};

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
fn it_grazes_exactly_as_the_python_did() {
    // Sixty moments grazing and five still, each picture's letters, summed as the Python
    // reference was (runner/ui.py, commit a0369db): the same sum means the same pictures.
    let mut graze = Graze::default();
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
    let mut graze = Graze::default();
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
    let lines = standing();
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
    // Pixel (1, 10) is wool over wool (1, 11): an upper half block, both colors.
    let cell = &lines[5].spans[1];
    assert_eq!(cell.content, "▀");
    assert!(cell.style.fg.is_some() && cell.style.bg.is_some());
    // The last row (pixels 14 and 15): legs over nothing.
    let cell = &lines[7].spans[3];
    assert_eq!(cell.content, "▀");
    assert_eq!(cell.style.bg, None);
    assert_eq!(art(&[[None; 16]; 16]).len(), 8);
}
