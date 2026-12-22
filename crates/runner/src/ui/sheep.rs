//! The sheep: the site's logo, pixel by pixel (W wool, F face and legs), drawn with half blocks,
//! each character two pixels, one above the other. While its agent works it grazes as on the
//! site (`crates/web/assets/sheep.js`): grass comes up, it grabs a tuft, lifts its head, chews,
//! swallows and blinks.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::colors::{Colors, Look};
use super::look::WOOL;

/// The logo, a row of pixels a line: `.` is no pixel.
const ROWS: [&str; 16] = [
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
/// Where its eyes are: wool-colored pixels in its face.
const EYES: [(i32, i32); 4] = [(11, 7), (14, 7), (11, 8), (14, 8)];
/// Where the grass grows, in front of the sheep.
const BLADES: [i32; 4] = [12, 13, 14, 15];
/// How tall each blade grows.
const TALL: [i32; 4] = [3, 2, 4, 2];
/// The last moment of a graze.
const LAST: u32 = 26;
/// How many moments it rests between grazes.
const REST: u32 = 14;

/// A picture of the sheep: the letter of each pixel, `[y][x]`.
pub(crate) type Pixels = [[Option<char>; 16]; 16];

/// The color of a pixel's letter: wool, face, and grass from dark to light.
fn color(c: char) -> Option<Color> {
    match c {
        'W' => Some(WOOL),
        'F' => Some(Color::Rgb(0x49, 0x45, 0x8d)),
        'g' => Some(Color::Rgb(0x1f, 0x8a, 0x4c)),
        'G' => Some(Color::Rgb(0x2f, 0xbf, 0x62)),
        'T' => Some(Color::Rgb(0x7e, 0xe8, 0x9b)),
        _ => None,
    }
}

/// Whether a pixel of the logo is part of its head, which moves when it grazes.
fn head(x: i32, y: i32, c: char) -> bool {
    (5..=10).contains(&y)
        && x >= 7
        && (c == 'F' || EYES.contains(&(x, y)) || (y == 5 && (x == 11 || x == 12)))
}

/// The logo's pixels, `(x, y, letter)`, row by row.
fn pixels() -> impl Iterator<Item = (i32, i32, char)> {
    ROWS.iter().zip(0..).flat_map(|(row, y)| {
        row.chars()
            .zip(0..)
            .filter(|&(c, _)| c != '.')
            .map(move |(c, x)| (x, y, c))
    })
}

/// One moment of grazing: how far the head is down, the grass, the tuft, the jaw, the blink.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Moment {
    /// How many pixels the head is down.
    dy: i32,
    /// How tall each blade of grass is.
    grass: [i32; 4],
    /// The tuft in its mouth: none, a bit, a whole one.
    mouth: i32,
    /// Whether its mouth is open, chewing.
    jaw: bool,
    /// Whether its eyes are shut.
    blink: bool,
}

/// The sheep standing still: the logo as it is.
pub(crate) fn still() -> Moment {
    Moment::default()
}

/// Sets a pixel, if it is in the picture.
fn put(px: &mut Pixels, x: i32, y: i32, c: char) {
    if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y))
        && x < 16
        && y < 16
    {
        px[y][x] = Some(c);
    }
}

/// The pixels of one moment.
pub(crate) fn frame(s: &Moment) -> Pixels {
    let mut px = [[None; 16]; 16];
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
        if !(s.jaw && y == 10 && x == 14) {
            let shut = s.blink && y == 7 && EYES.contains(&(x, y));
            put(&mut px, x, y + s.dy, if shut { 'F' } else { c });
        }
    }
    for (&x, &tall) in BLADES.iter().zip(&s.grass) {
        for j in 0..tall {
            let c = if j == tall - 1 {
                'T'
            } else if j == 0 {
                'g'
            } else {
                'G'
            };
            put(&mut px, x, 14 - j, c);
        }
    }
    if s.mouth > 0 {
        let y = 11 + s.dy + i32::from(s.jaw);
        put(&mut px, 15, y, 'G');
        if s.mouth > 1 {
            put(&mut px, 14, y, 'G');
            put(&mut px, 13, y + 1, 'T');
            put(&mut px, 15, y + 1, 'T');
        }
    }
    px
}

/// One step from `v` toward `goal`.
fn toward(v: i32, goal: i32) -> i32 {
    v + (goal - v).signum()
}

/// Moment `t` of grazing, applied to `s`.
pub(crate) fn step(s: &mut Moment, t: u32) {
    match t {
        0..=5 => {
            for ((h, &tall), i) in s.grass.iter_mut().zip(&TALL).zip(0..) {
                if t > i {
                    *h = toward(*h, tall);
                }
            }
            if t > 2 {
                s.dy = toward(s.dy, 3);
            }
        }
        6 => (s.grass, s.mouth) = ([3, 0, 1, 2], 2),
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

/// Eight lines of sixteen characters: the pixels `px`, two to a character.
pub(crate) fn art(px: &Pixels) -> Vec<Line<'static>> {
    px.chunks(2)
        .map(|pair| {
            let (top, low) = (&pair[0], pair.get(1));
            (0..16)
                .map(|x| cell(top[x], low.and_then(|l| l[x])))
                .collect::<Line<'static>>()
        })
        .collect()
}

/// One character: the pixel above and the one below. Two of a color are a space on that color,
/// which has no edge for a font to draw badly. Else always the lower half block, with the pixel
/// above as its background: in Mac Terminal the upper one starts below the line's top, which
/// leaves a gap. With no pixel below, the colors are reversed, so the half block is drawn in the
/// terminal's own background.
fn cell(top: Option<char>, low: Option<char>) -> Span<'static> {
    let half = |style| Span::styled("▄", style);
    match (top.and_then(color), low.and_then(color)) {
        (Some(t), Some(l)) if t == l => Span::styled(" ", Style::new().bg(t)),
        (Some(t), Some(l)) => half(Style::new().fg(l).bg(t)),
        (Some(t), None) => half(Style::new().fg(t).add_modifier(Modifier::REVERSED)),
        (None, Some(l)) => half(Style::new().fg(l)),
        (None, None) => Span::raw(" "),
    }
}

/// The picture as `look` can show it. Without colors, its face would be one with its wool: what's
/// left is its shape, with holes for its eyes (wool between two pixels of its face).
fn seen(mut px: Pixels, look: Look) -> Pixels {
    if look.colors == Colors::Bare {
        for row in &mut px {
            let was = *row;
            for (x, c) in row.iter_mut().enumerate() {
                let beside = |i: Option<usize>| i.and_then(|i| was.get(i)).copied().flatten();
                let eye = *c == Some('W')
                    && beside(x.checked_sub(1)) == Some('F')
                    && beside(x.checked_add(1)) == Some('F');
                *c = c.filter(|_| !eye).map(|_| 'W');
            }
        }
    }
    px
}

/// The sheep standing still, as lines, for a terminal that looks like `look`.
pub(crate) fn standing(look: Look) -> Vec<Line<'static>> {
    art(&seen(frame(&still()), look))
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
    pub(crate) fn next(&mut self, on: bool) -> Pixels {
        if !on || self.rest > 0 {
            self.rest = self.rest.saturating_sub(1);
            if !on {
                (self.s, self.t) = (still(), 0);
            }
            return seen(frame(&self.s), self.look);
        }
        step(&mut self.s, self.t);
        self.t += 1;
        if self.t > LAST {
            (self.s, self.t, self.rest) = (still(), 0, REST);
        }
        seen(frame(&self.s), self.look)
    }
}
