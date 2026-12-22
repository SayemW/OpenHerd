//! Emoji made of several, on an agent's screen.
//!
//! The box's terminal (tmux) puts an emoji and what's joined to it in two columns: a family of
//! three, a thumb with its skin's color, two flags in a row. The screen that reads it here
//! ([`vt100`]) gives each its own columns, so all that follows on the line would be off. So what's
//! joined to an emoji is left out before: the family shows as its first member, the thumb as a
//! thumb. The same goes for words from elsewhere, as terminals differ on it too.

use unicode_width::UnicodeWidthChar;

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
}

impl Joined {
    /// `bytes`, without what's joined to an emoji.
    pub(crate) fn alone(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.rest);
        all.extend_from_slice(bytes);
        let mut out = String::with_capacity(all.len()).into_bytes();
        let mut chunks = all.utf8_chunks().peekable();
        while let Some(chunk) = chunks.next() {
            for c in chunk.valid().chars().filter_map(|c| self.shown(c)) {
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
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
            // A skin's color. An emoji that's narrow by itself is wide with one.
            '\u{1f3fb}'..='\u{1f3ff}' if fits && self.before > 1 => Some(AS_EMOJI),
            // Half a flag: after the first, or after a whole one.
            '\u{1f1e6}'..='\u{1f1ff}' if fits && self.before > 1 => half.then(|| as_shown(c)),
            // Letters some languages join stay: none is to be lost.
            _ if joins && fits && !c.is_alphanumeric() && !c.is_control() => None,
            _ if fits && c.width() == Some(0) => Some(c),
            _ => {
                self.before = if c.is_control() { 0 } else { c.len_utf8() };
                self.half = flag_half(c);
                return Some(as_shown(c));
            }
        };
        self.before = joined;
        shown
    }
}

/// Whether `c` is half a flag: two of them, the letters of its country, are the flag.
pub(crate) fn flag_half(c: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&c)
}

/// `c`, or on Windows the letter that half a flag stands for. Windows has no flags to show, and
/// its console gives each half two columns, so what follows would be off.
fn as_shown(c: char) -> char {
    if cfg!(windows) { letter(c) } else { c }
}

/// The letter `c` stands for if it's half a flag: F and I are Finland's. Else `c`.
fn letter(c: char) -> char {
    let nth = u32::from(c).checked_sub(0x1f1e6);
    let small = nth.and_then(|n| char::from_digit(n.checked_add(10)?, 36));
    small.map_or(c, |l| l.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::{Joined, letter};

    #[test]
    fn a_flag_is_two_letters_on_windows() {
        let shown = |c: char| -> String { [c].into_iter().map(letter).collect() };
        assert_eq!(shown('\u{1f1e6}') + &shown('\u{1f1ff}'), "AZ");
        assert_eq!(shown('a') + &shown('\u{1f600}'), "a\u{1f600}");
        let flag = Joined::default().alone("\u{1f1eb}\u{1f1ee}|".as_bytes());
        let right = if cfg!(windows) {
            "FI|"
        } else {
            "\u{1f1eb}\u{1f1ee}|"
        };
        assert_eq!(String::from_utf8_lossy(&flag), right);
    }
}
