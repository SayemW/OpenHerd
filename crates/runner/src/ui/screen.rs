//! The whole terminal, for the window and the runner's questions: its own screen (the person's
//! scrollback comes back after), keys as they're pressed (raw mode: Ctrl-C is a key), pastes and
//! the mouse.

use std::fmt::Display;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use ratatui::backend::TerminaBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::{Frame, Terminal};
use termina::escape::csi::{
    Csi, DecPrivateMode, DecPrivateModeCode as Code, Edit, EraseInDisplay, Keyboard,
    KittyKeyboardFlags, Mode, Window,
};
use termina::escape::osc::Osc;
use termina::event::{KeyCode, KeyEvent, KeyEventKind, Modifiers, MouseButton, MouseEventKind};
use termina::{Event, PlatformTerminal, Terminal as _};

use super::colors::Look;
use super::drawn::{Drawn, behind_signs};
use super::input::Input;
use super::look::clip;

/// A key the runner acts on, or a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// ↑
    Up,
    /// ↓
    Down,
    /// Enter
    Enter,
    /// The space bar
    Space,
    /// Esc
    Esc,
    /// F1
    F1,
    /// Ctrl-C
    CtrlC,
    /// Any other character
    Char(char),
    /// A click with the left button, at this column and row (from 0).
    Click {
        /// Its column.
        x: u16,
        /// Its row.
        y: u16,
    },
    /// The wheel, by a row: up is -1, down is 1.
    Scroll(isize),
}

/// The key or click an event is, if the runner acts on it: not a key let go, nor a mouse moved.
pub(crate) fn key_of(event: &Event) -> Option<Key> {
    match event {
        Event::Key(k) if k.kind != KeyEventKind::Release => key(k),
        Event::Mouse(m)
            if m.kind == MouseEventKind::Down(MouseButton::Left) && m.modifiers.is_empty() =>
        {
            Some(Key::Click {
                x: m.column,
                y: m.row,
            })
        }
        Event::Mouse(m) if m.kind == MouseEventKind::ScrollUp => Some(Key::Scroll(-1)),
        Event::Mouse(m) if m.kind == MouseEventKind::ScrollDown => Some(Key::Scroll(1)),
        _ => None,
    }
}

/// The key a key press is.
fn key(k: &KeyEvent) -> Option<Key> {
    let ctrl = k.modifiers.contains(Modifiers::CONTROL);
    Some(match k.code {
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Enter => Key::Enter,
        KeyCode::Escape => Key::Esc,
        KeyCode::Function(1) => Key::F1,
        KeyCode::Char('c') if ctrl => Key::CtrlC,
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) if !ctrl => Key::Char(c),
        _ => return None,
    })
}

/// Lines in a part of the screen: each cut to its width (with …), in its colors, top to bottom.
pub(crate) fn put_lines(buf: &mut Buffer, area: Rect, lines: &[Line<'static>], look: Look) {
    let area = area.intersection(buf.area);
    for (line, y) in lines.iter().zip(area.top()..area.bottom()) {
        let shown = look.line(&clip(line, usize::from(area.width)));
        buf.set_line(area.left(), y, &shown, area.width);
    }
}

/// What the terminal does while it's taken over: a screen of its own, clicks, drags and whether it
/// has the focus told, and a paste told as one.
const MODES: [Code; 5] = [
    Code::ClearAndEnableAlternateScreen,
    Code::ButtonEventMouse,
    Code::SGRMouse,
    Code::FocusTracking,
    Code::BracketedPaste,
];

/// The escape that turns a mode of the terminal on, or off.
fn mode(code: Code, on: bool) -> Csi {
    let code = DecPrivateMode::Code(code);
    Csi::Mode(if on {
        Mode::SetDecPrivateMode(code)
    } else {
        Mode::ResetDecPrivateMode(code)
    })
}

/// Names the terminal's tab, and has the terminal remember what it was called.
fn named() -> String {
    let remember = Csi::Window(Box::new(Window::PushIconAndWindowTitle));
    format!("{remember}{}", Osc::SetIconNameAndWindowTitle("OpenHerd"))
}

/// Gives the tab its name back. One that remembers none gets an empty name, for which it shows its
/// own, as after Microsoft's `edit`.
fn unnamed() -> String {
    let back = Csi::Window(Box::new(Window::PopIconAndWindowTitle));
    format!("{}{back}", Osc::SetIconNameAndWindowTitle(""))
}

/// The terminal, taken over until dropped.
pub(crate) struct Screen {
    /// Where it draws.
    term: Terminal<Drawn<TerminaBackend<PlatformTerminal>>>,
    /// Where its keys and clicks come from.
    input: Input,
    /// How it shows colors.
    look: Look,
}

impl Screen {
    /// Takes the terminal over: its own screen, raw keys, clicks, pastes, no cursor.
    pub(crate) fn open() -> io::Result<Self> {
        // First: it may ask the terminal, whose answer comes in like keys.
        let look = Look::here();
        let mut here = PlatformTerminal::new()?;
        here.enter_raw_mode()?;
        let input = Input::new(&here)?;
        let mut screen = Self {
            term: Terminal::new(Drawn(TerminaBackend::new(here)))?,
            input,
            look,
        };
        screen.put(named())?;
        for code in MODES {
            screen.put(mode(code, true))?;
        }
        // Keys that otherwise look alike told apart (Shift+Enter, Enter), where a terminal can.
        let apart = KittyKeyboardFlags::DISAMBIGUATE_ESCAPE_CODES;
        screen.put(Csi::Keyboard(Keyboard::PushFlags(apart)))?;
        // Cleared here, not with ratatui's `clear`: that asks the terminal where its cursor is,
        // and one that doesn't answer in time would keep the window from opening.
        screen.put(Csi::Edit(Edit::EraseInDisplay(
            EraseInDisplay::EraseDisplay,
        )))?;
        screen.term.hide_cursor()?;
        Ok(screen)
    }

    /// Writes an escape, or anything else, to the terminal as it is.
    pub(crate) fn put(&mut self, what: impl Display) -> io::Result<()> {
        let out = &mut self.term.backend_mut().0;
        write!(out, "{what}")?;
        Write::flush(out)
    }

    /// How it shows colors.
    pub(crate) fn look(&self) -> Look {
        self.look
    }

    /// What ends a wait for an event from another thread.
    pub(crate) fn waker(&self) -> impl Fn() + Clone + Send + Sync + 'static {
        self.input.waker()
    }

    /// Draws all of it at once.
    pub(crate) fn frame(&mut self, draw: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        // A terminal that can holds what it shows until all of it is drawn.
        write!(
            self.term.backend_mut().0,
            "{}",
            mode(Code::SynchronizedOutput, true)
        )?;
        self.term.draw(|f| {
            draw(f);
            behind_signs(f.buffer_mut());
        })?;
        self.put(mode(Code::SynchronizedOutput, false))
    }

    /// Shows `lines`, from the top.
    pub(crate) fn draw(&mut self, lines: &[Line<'static>]) -> io::Result<()> {
        let look = self.look;
        self.frame(|f| {
            let area = f.area();
            put_lines(f.buffer_mut(), area, lines, look);
        })
    }

    /// The next event, or none after `wait` or once woken ([`Screen::waker`]).
    pub(crate) fn event(&mut self, wait: Duration) -> io::Result<Option<Event>> {
        self.input.next(wait)
    }

    /// The next key or click, or none after `wait` (or once the terminal changed size).
    pub(crate) fn key(&mut self, wait: Duration) -> io::Result<Option<Key>> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.event(left)? {
                None | Some(Event::WindowResized(_)) => return Ok(None),
                Some(event) => {
                    if let Some(key) = key_of(&event) {
                        return Ok(Some(key));
                    }
                }
            }
        }
    }
}

impl Drop for Screen {
    /// Gives the terminal back as it was: the person's screen, their cursor, keys as lines.
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let out = &mut self.term.backend_mut().0;
            self.input.end(|question| {
                let _ = write!(out, "{question}").and_then(|()| Write::flush(out));
            });
        }
        // Each is undone even if another fails: nothing more can be done about one that does.
        let _ = self.put(Csi::Keyboard(Keyboard::PopFlags(1)));
        let _ = self.term.show_cursor();
        for code in MODES.into_iter().rev() {
            let _ = self.put(mode(code, false));
        }
        let _ = self.put(unnamed());
    }
}

/// Has the terminal read lines again, until dropped, whatever the program before left it doing: one
/// that was killed can leave a Windows console reading single keys, unseen.
pub(crate) fn lines_again() -> Option<impl Sized> {
    let mut here = PlatformTerminal::new().ok()?;
    here.enter_cooked_mode().ok()?;
    Some(here)
}

#[cfg(test)]
mod tests {
    use super::{named, unnamed};

    #[test]
    fn the_tab_is_named_and_gets_its_name_back() {
        assert_eq!(named(), "\x1b[22;0t\x1b]0;OpenHerd\x1b\\");
        assert_eq!(unnamed(), "\x1b]0;\x1b\\\x1b[23;0t");
    }
}
