//! The sheep: the site's logo, a character for each pixel (W wool, F face and legs). A pixel is a
//! space on its color, so no font draws any of it: block characters leave hairlines wherever a
//! font or its line spacing doesn't fill the line, as in Mac Terminal. While its agent works it
//! grazes as on the site (`crates/web/assets/sheep.js`): grass comes up, it grabs a tuft, lifts
//! its head, chews, swallows and blinks.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::colors::{Colors, Look};
use super::look::WOOL;

/// The logo in characters, `.` for none. The site's is 16 by 13 square pixels, and a character is
/// about twice as tall as it's wide: 20 by 8 of them have its shape, and fewer columns, or more
/// rows, squeeze it (a test holds it to that).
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
/// How many columns the sheep has.
pub(crate) const COLS: usize = 20;
/// How many rows it has.
pub(crate) const LINES: usize = 8;
/// Where its eyes are: wool-colored pixels in its face.
const EYES: [(i32, i32); 2] = [(14, 4), (18, 4)];
/// The row its legs and the grass stand on.
const GROUND: i32 = 7;
/// How far down its head goes to graze.
const DOWN: i32 = 2;
/// Where the grass grows, in front of the sheep.
const BLADES: [i32; 5] = [15, 16, 17, 18, 19];
/// How tall each blade grows.
const GROWN: [i32; 5] = [2, 1, 2, 1, 2];
/// The last moment of a graze.
const LAST: u32 = 26;
/// How many moments it rests between grazes.
const REST: u32 = 14;

/// A picture of the sheep: the letter of each pixel, `[y][x]`.
type Pixels = [[Option<char>; COLS]; LINES];

/// The color of a pixel's letter: wool, face, grass and its tips.
fn color(c: char) -> Option<Color> {
    match c {
        'W' => Some(WOOL),
        'F' => Some(Color::Rgb(0x49, 0x45, 0x8d)),
        'G' => Some(Color::Rgb(0x2f, 0xbf, 0x62)),
        'T' => Some(Color::Rgb(0x7e, 0xe8, 0x9b)),
        _ => None,
    }
}

/// Whether a pixel of the logo is part of its head, which moves when it grazes.
fn head(x: i32, y: i32, c: char) -> bool {
    (2..=5).contains(&y)
        && x >= 9
        && (c == 'F' || EYES.contains(&(x, y)) || (y == 2 && (14..=16).contains(&x)))
}

/// The logo's pixels, `(x, y, letter)`, row by row.
fn pixels() -> impl Iterator<Item = (i32, i32, char)> {
    LOGO.iter().zip(0..).flat_map(|(row, y)| {
        row.chars()
            .zip(0..)
            .filter(|&(c, _)| c != '.')
            .map(move |(c, x)| (x, y, c))
    })
}

/// One moment of grazing: how far the head is down, the grass, the tuft, the jaw, the blink.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Moment {
    /// How many pixels the head is down.
    dy: i32,
    /// How tall each blade of grass is.
    grass: [i32; 5],
    /// The tuft in its mouth: none, a bit, a whole one.
    mouth: i32,
    /// Whether its mouth is open, chewing.
    jaw: bool,
    /// Whether its eyes are shut.
    blink: bool,
}

/// The sheep standing still: the logo as it is.
fn still() -> Moment {
    Moment::default()
}

/// Sets a pixel, if it is in the picture.
fn put(px: &mut Pixels, x: i32, y: i32, c: char) {
    if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y))
        && x < COLS
        && y < LINES
    {
        px[y][x] = Some(c);
    }
}

/// The pixels of one moment.
fn frame(s: &Moment) -> Pixels {
    let mut px = [[None; COLS]; LINES];
    for (x, y, c) in pixels().filter(|&(x, y, c)| !head(x, y, c)) {
        put(&mut px, x, y, c);
    }
    let heads = || pixels().filter(|&(x, y, c)| head(x, y, c));
    if s.dy != 0 {
        // Where the head was stays wool: tucked under the fleece, not fallen off.
        for (x, y, _) in heads() {
            put(&mut px, x, y, 'W');
        }
    }
    for (x, y, c) in heads() {
        let shut = s.blink && EYES.contains(&(x, y));
        put(&mut px, x, y + s.dy, if shut { 'F' } else { c });
    }
    for (&x, &tall) in BLADES.iter().zip(&s.grass) {
        for j in 0..tall {
            put(
                &mut px,
                x,
                GROUND - j,
                if j == tall - 1 { 'T' } else { 'G' },
            );
        }
    }
    // The tuft hangs from its mouth, and sways as it chews.
    for i in 0..s.mouth {
        put(&mut px, 19 - i - i32::from(s.jaw), 6 + s.dy, 'G');
    }
    px
}

/// One step from `v` toward `goal`.
fn toward(v: i32, goal: i32) -> i32 {
    v + (goal - v).signum()
}

/// Moment `t` of grazing, applied to `s`.
fn step(s: &mut Moment, t: u32) {
    match t {
        0..=5 => {
            for ((h, &tall), i) in s.grass.iter_mut().zip(&GROWN).zip(0..) {
                if t > i {
                    *h = toward(*h, tall);
                }
            }
            if t > 2 {
                s.dy = toward(s.dy, DOWN);
            }
        }
        6 => (s.grass, s.mouth) = ([2, 0, 1, 0, 1], 2),
        7..=9 => s.dy = toward(s.dy, 0),
        10..=19 => {
            s.jaw = t.is_multiple_of(2);
            if t == 15 {
                s.mouth = 1;
            }
        }
        20 => (s.jaw, s.mouth) = (false, 0),
        21 | 22 => s.blink = true,
        _ => {
            s.blink = false;
            s.grass = s.grass.map(|h| toward(h, 0));
        }
    }
}

/// The pixels `px` as lines, for a terminal that looks like `look`.
fn art(px: &Pixels, look: Look) -> Vec<Line<'static>> {
    let line = |row: &[Option<char>; COLS]| row.iter().map(|&c| cell(c, look)).collect();
    px.iter().map(line).collect()
}

/// One pixel: a space on its color. Without colors they're the greys that text has: a shade
/// character, or a space in reverse video, so that the wool is always paler than the face (as
/// chafa draws pictures without colors).
fn cell(c: Option<char>, look: Look) -> Span<'static> {
    let Some((c, on)) = c.and_then(|c| Some((c, color(c)?))) else {
        return Span::raw(" ");
    };
    let shade = match (c, look.light) {
        ('W', false) | ('F', true) => None,
        ('F', false) | ('G' | 'T', true) => Some("▒"),
        _ => Some("░"),
    };
    match shade {
        Some(shade) if look.colors == Colors::Bare => Span::raw(shade),
        _ => Span::styled(" ", Style::new().bg(on)),
    }
}

/// The sheep standing still, as lines, for a terminal that looks like `look`.
pub(crate) fn standing(look: Look) -> Vec<Line<'static>> {
    art(&frame(&still()), look)
}

/// The sheep over time: a graze, then a rest, again and again, while its agent works.
#[derive(Debug)]
pub(crate) struct Graze {
    /// How the terminal shows it.
    look: Look,
    /// Where it is now.
    s: Moment,
    /// The next moment of the graze.
    t: u32,
    /// How many moments of rest are left.
    rest: u32,
}

impl Graze {
    /// The sheep before its first graze, for a terminal that looks like `look`.
    pub(crate) fn new(look: Look) -> Self {
        Self {
            look,
            s: still(),
            t: 0,
            rest: 0,
        }
    }

    /// The next picture: grazing if `on`, else standing still.
    pub(crate) fn next(&mut self, on: bool) -> Vec<Line<'static>> {
        self.graze(on);
        art(&frame(&self.s), self.look)
    }

    /// Moves on by a moment.
    fn graze(&mut self, on: bool) {
        if !on || self.rest > 0 {
            self.rest = self.rest.saturating_sub(1);
            if !on {
                (self.s, self.t) = (still(), 0);
            }
            return;
        }
        step(&mut self.s, self.t);
        self.t += 1;
        if self.t > LAST {
            (self.s, self.t, self.rest) = (still(), 0, REST);
        }
    }
}
