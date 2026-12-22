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
