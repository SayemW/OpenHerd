//! Emoji made of several, on an agent's screen.
//!
//! The box's terminal (tmux) puts an emoji and what's joined to it in two columns: a family of
//! three, a thumb with its skin's color, two flags in a row. The screen that reads it here
//! ([`vt100`]) gives each its own columns, so all that follows on the line would be off. So what's
//! joined to an emoji is left out before: the family shows as its first member, the thumb as a
//! thumb. The same goes for words from elsewhere, as terminals differ on it too.
//!
//! A flag is two letters of one column each there, and one sign of two columns in tmux: half of one
//! too, which it may show for a moment as an app writes it. Once its first column is written over,
//! tmux counts on the second being cleared with it. So a flag is put on one sign that's two columns
//! wide ([`FLAG`]), and is itself again where it's drawn ([`flags`]).

use std::borrow::Cow;

use unicode_width::UnicodeWidthChar;

/// What a flag's letters are put on, as Unicode does for Scotland's: a black flag, and then each
/// letter as a tag, which takes no column. Unicode's own are small letters, these are capitals.
const FLAG: char = '\u{1f3f4}';
/// The first of those tags, an A.
const TAGS: u32 = 0xe0041;
/// The first half of a flag there is, an A too.
const HALVES: u32 = 0x1f1e6;

/// Joins the letter after it to the one before it.
const JOINER: char = '\u{200d}';
/// Has the letter before it shown as an emoji, two columns wide.
const AS_EMOJI: char = '\u{fe0f}';
/// The most bytes tmux joins (its `UTF8_SIZE`). What comes after them it shows by itself.
const MOST: usize = 21;

/// What a terminal writes, with emoji of one part.
#[derive(Debug, Default)]
pub(crate) struct Joined {
    /// The start of a letter whose other bytes haven't come yet.
    rest: Vec<u8>,
    /// How many bytes the letter before is with what's joined to it: 0 after none.
    before: usize,
    /// Whether the next letter is joined to it.
    joins: bool,
    /// Whether it's the first half of a flag.
    half: bool,
    /// How many columns it takes.
    cols: usize,
}

impl Joined {
    /// `bytes`, without what's joined to an emoji, and each flag as one sign ([`flags`]).
    pub(crate) fn alone(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.rest);
        all.extend_from_slice(bytes);
        let mut out = String::with_capacity(all.len()).into_bytes();
        let mut chunks = all.utf8_chunks().peekable();
        while let Some(chunk) = chunks.next() {
            for c in chunk.valid().chars() {
                let shown = self.shown(c);
                let on = self.half.then_some(FLAG);
                for c in on.into_iter().chain(shown) {
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
            let cut = chunk.invalid();
            let starts = str::from_utf8(cut).is_err_and(|e| e.error_len().is_none());
            if starts && chunks.peek().is_none() {
                self.rest = cut.to_vec();
            } else {
                out.extend_from_slice(cut);
            }
        }
        out
    }

    /// What's shown of the next letter, `c`.
    fn shown(&mut self, c: char) -> Option<char> {
        let joined = self.before + c.len_utf8();
        let fits = self.before > 0 && joined <= MOST;
        let (joins, half) = (self.joins, self.half);
        (self.joins, self.half) = (false, false);
        let shown = match c {
            JOINER if fits => {
                self.joins = true;
                None
            }
            // A skin's color, or what makes an emoji of a sign: one that's narrow by itself is
            // wide with it.
            AS_EMOJI if fits && self.cols == 2 => None,
            '\u{1f3fb}'..='\u{1f3ff}' if fits && self.before > 1 => {
                (std::mem::replace(&mut self.cols, 2) < 2).then_some(AS_EMOJI)
            }
            // Half a flag: after the first, or after a whole one.
            '\u{1f1e6}'..='\u{1f1ff}' if fits && self.before > 1 => half.then(|| tag(c)),
            // Letters some languages join stay: none is to be lost.
            _ if joins && fits && !c.is_alphanumeric() && !c.is_control() => None,
            _ if fits && c.width() == Some(0) => Some(c),
            _ => {
                self.before = if c.is_control() { 0 } else { c.len_utf8() };
                self.half = flag_half(c);
                self.cols = c.width().unwrap_or(0);
                return Some(tag(c));
            }
        };
        self.before = joined;
        shown
    }
}

/// `text` with the flags in it as they're to be drawn: as letters on Windows. It has no flags to
/// show, and its console gives each half two columns, so what follows would be off.
pub(crate) fn flags(text: &str) -> Cow<'_, str> {
    flags_as(text, cfg!(windows))
}

/// `text` with the flags in it as `letters`, F and I for Finland's, or as they are.
pub(crate) fn flags_as(text: &str, letters: bool) -> Cow<'_, str> {
    if !text.contains(FLAG) {
        return text.into();
    }
    let first = if letters { u32::from('A') } else { HALVES };
    let half = |c: char| char::from_u32(nth(c, TAGS)? + first);
    let mut shown = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != FLAG || chars.peek().copied().and_then(half).is_none() {
            shown.push(half(c).unwrap_or(c));
        }
    }
    shown.into()
}

/// Whether `c` is half a flag: two of them, the letters of its country, are the flag.
fn flag_half(c: char) -> bool {
    nth(c, HALVES).is_some()
}

/// Half a flag as the tag it is on a [`FLAG`]; any other letter as it is.
fn tag(c: char) -> char {
    let tag = nth(c, HALVES).and_then(|n| char::from_u32(TAGS + n));
    tag.unwrap_or(c)
}

/// Which letter of the alphabet `c` is, from 0, where `first` is the A.
fn nth(c: char, first: u32) -> Option<u32> {
    u32::from(c).checked_sub(first).filter(|n| *n < 26)
}

#[cfg(test)]
mod tests {
    use super::{Joined, flags_as};

    /// What tmux writes as an app writes `😀 👨‍👩‍👧 🇫🇮 ❤️ 👍🏽|` a letter at a time: each emoji again
    /// from its start, as more of it comes.
    const IN_STEPS: [&str; 14] = [
        "\u{1f600} ",
        "\u{1f468}",
        "\x08\x08\u{1f468}\u{200d}",
        "\x08\x08\u{1f468}\u{200d}\u{1f469}",
        "\x08\x08\u{1f468}\u{200d}\u{1f469}\u{200d}",
        "\x08\x08\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        " ",
        "\u{1f1eb}",
        "\x08\x08\u{1f1eb}\u{1f1ee}",
        " \u{2764}",
        "\x08\u{2764}\u{fe0f}",
        " \u{1f44d}",
        "\x08\x08\u{1f44d}\u{1f3fd}",
        "|",
    ];

    #[test]
    fn a_line_written_in_steps_is_the_line() {
        let mut joined = Joined::default();
        let mut screen = vt100::Parser::default();
        for step in IN_STEPS {
            screen.process(&joined.alone(step.as_bytes()));
        }
        assert_eq!(screen.screen().cursor_position(), (0, 15));
        for (letters, flag) in [(false, "\u{1f1eb}\u{1f1ee}"), (true, "FI")] {
            let line = ["\u{1f600} \u{1f468} ", flag, " \u{2764}\u{fe0f} \u{1f44d}|"].concat();
            assert_eq!(flags_as(&screen.screen().contents(), letters), line);
        }
    }

    #[test]
    fn only_flags_are_drawn_as_letters() {
        // A to Z, half a flag, and Scotland's: a black flag with small letters on it.
        let scotland = "\u{1f3f4}\u{e0067}\u{e0062}";
        let text = ["\u{1f1e6}\u{1f1ff}|\u{1f1eb}|a\u{1f600}", scotland].concat();
        let read = Joined::default().alone(text.as_bytes());
        let read = String::from_utf8(read).unwrap();
        assert_eq!(flags_as(&read, false), text);
        assert_eq!(
            flags_as(&read, true),
            ["AZ|F|a\u{1f600}", scotland].concat()
        );
    }
}
