//! Emoji made of several, on an agent's screen.
//!
//! The box's terminal (tmux) puts an emoji and what's joined to it in two columns: a family of
//! three, a thumb with its skin's color, two flags in a row. The screen that reads it here
//! ([`vt100`]) gives each its own columns, so all that follows on the line would be off. So what's
//! joined to an emoji is left out before: the family shows as its first member, the thumb as a
//! thumb.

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
            '\u{1f1e6}'..='\u{1f1ff}' if fits && self.before > 1 => half.then_some(c),
            // Letters some languages join stay: none is to be lost.
            _ if joins && fits && !c.is_alphanumeric() && !c.is_control() => None,
            _ if fits && c.width() == Some(0) => Some(c),
            _ => {
                self.before = if c.is_control() { 0 } else { c.len_utf8() };
                self.half = flag_half(c);
                return Some(c);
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
