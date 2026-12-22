//! What the person does in their terminal: keys, pastes and clicks, and the size they give it.
//!
//! termina reads the escapes they come as. Where it also reads the terminal ([`tty`]), it's used
//! whole. On Windows it takes a letter of two halves (an emoji) for two letters it doesn't know,
//! so there the console is read here ([`console`]), whole letters at a time.

#[cfg(windows)]
mod console;
#[cfg(unix)]
mod tty;

#[cfg(windows)]
pub(crate) use console::Input;
#[cfg(unix)]
pub(crate) use tty::Input;

/// Letters read in UTF-16, as Windows has them, where one can come in two halves.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub(super) struct Halves {
    /// The first half of a letter whose second hasn't come yet.
    first: Option<u16>,
}

#[cfg(any(windows, test))]
impl Halves {
    /// The letters `units` are, after those before them.
    pub(super) fn letters(&mut self, units: impl IntoIterator<Item = u16>) -> String {
        let mut all: Vec<u16> = self.first.take().into_iter().chain(units).collect();
        self.first = all.pop_if(|last| (0xD800..0xDC00).contains(last));
        String::from_utf16_lossy(&all)
    }
}

/// The Alt key, as Windows numbers keys.
#[cfg(any(windows, test))]
const ALT: u16 = 0x12;

/// Whether a key event of Windows' console types its letter, `unit`: `key` went `down`, or up, at
/// its `place` on the keyboard.
#[cfg(any(windows, test))]
pub(super) fn types(down: bool, key: u16, place: u16, unit: u16) -> bool {
    if down {
        // A key that types nothing (Shift by itself) has a place on the keyboard; what the
        // terminal sends has none, not even for its 0 (Ctrl+Space).
        unit != 0 || place == 0
    } else {
        // A letter that's on no key, such as an emoji pasted in the classic console, comes as Alt
        // held while its number is typed: it's there as Alt goes up. As crossterm has it.
        key == ALT && unit != 0
    }
}

/// The console's answer that all is well, as it comes: a letter at a time, maybe.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub(super) struct Answer {
    /// How much of it has come.
    come: usize,
}

#[cfg(any(windows, test))]
impl Answer {
    /// The whole of it.
    const WHOLE: &[u8] = b"\x1b[0n";

    /// Whether it's whole with `unit`, the next that was read.
    pub(super) fn ends(&mut self, unit: u16) -> bool {
        if Self::WHOLE.get(self.come).copied().map(u16::from) != Some(unit) {
            self.come = 0;
        }
        self.come += usize::from(u16::from(Self::WHOLE[self.come]) == unit);
        self.come == Self::WHOLE.len()
    }
}
