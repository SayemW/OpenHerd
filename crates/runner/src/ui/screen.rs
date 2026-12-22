//! The whole terminal, for Home and its questions: its own screen (the person's scrollback comes
//! back after), no cursor, keys one at a time (raw mode: Ctrl-C is a key), and clicks.

use std::io::{self, Stdout, Write};
use std::time::{Duration, Instant};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{cursor, execute};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::text::Line;

use super::colors::Look;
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
    /// F2
    F2,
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
}

/// The key or click an event is, if the runner acts on it. Windows reports keys let go too, and
/// every move of the mouse: those are none.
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
        _ => None,
    }
}

/// The key a key press is.
fn key(k: &KeyEvent) -> Option<Key> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    Some(match k.code {
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::F(1) => Key::F1,
        KeyCode::F(2) => Key::F2,
        KeyCode::Char('c') if ctrl => Key::CtrlC,
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) if !ctrl => Key::Char(c),
        _ => return None,
    })
}

/// Lines on a screen: each cut to its width (with …), in its colors, top to bottom.
pub(crate) fn put_lines(buf: &mut Buffer, lines: &[Line<'static>], look: Look) {
    let area = buf.area;
    for (line, y) in lines.iter().zip(area.top()..area.bottom()) {
        let shown = look.line(&clip(line, usize::from(area.width)));
        buf.set_line(area.left(), y, &shown, area.width);
    }
}

/// The terminal, taken over until dropped.
pub(crate) struct Screen {
    /// Where it draws.
    term: Terminal<CrosstermBackend<Stdout>>,
    /// How it shows colors.
    look: Look,
}

impl Screen {
    /// Takes the terminal over: its own screen, raw keys, clicks, no cursor.
    pub(crate) fn open() -> io::Result<Self> {
        // First: it may ask the terminal, whose answer comes in like keys.
        let look = Look::here();
        terminal::enable_raw_mode()?;
        let made = (|| {
            // Cleared here, not with ratatui's `clear`: that asks the terminal where its cursor
            // is, and a terminal that doesn't answer in time would keep Home from opening.
            execute!(
                io::stdout(),
                EnterAlternateScreen,
                cursor::Hide,
                terminal::Clear(terminal::ClearType::All),
                cursor::MoveTo(0, 0)
            )?;
            clicks(&mut io::stdout(), true)?;
            Terminal::new(CrosstermBackend::new(io::stdout()))
        })();
        match made {
            Ok(term) => Ok(Self { term, look }),
            Err(e) => {
                restore();
                Err(e)
            }
        }
    }

    /// How it shows colors.
    pub(crate) fn look(&self) -> Look {
        self.look
    }

    /// Its size: columns and rows, at least 20 by 8.
    pub(crate) fn size(&self) -> (u16, u16) {
        let size = self.term.size().map_or((100, 30), |s| (s.width, s.height));
        (size.0.max(20), size.1.max(8))
    }

    /// Shows `lines`, from the top.
    pub(crate) fn draw(&mut self, lines: &[Line<'static>]) -> io::Result<()> {
        let look = self.look;
        self.term.draw(|f| put_lines(f.buffer_mut(), lines, look))?;
        Ok(())
    }

    /// The next key or click, or none after `wait` (or once the terminal changed size).
    // A method, though crossterm reads the keys: keys are read only while the screen is taken.
    #[allow(clippy::unused_self)]
    pub(crate) fn key(&mut self, wait: Duration) -> io::Result<Option<Key>> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || !event::poll(left)? {
                return Ok(None);
            }
            let got = event::read()?;
            if matches!(got, Event::Resize(..)) {
                return Ok(None);
            }
            if let Some(key) = key_of(&got) {
                return Ok(Some(key));
            }
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        restore();
    }
}

/// The terminal, kept on a screen of its own for a program that takes it over, and until Home shows
/// again: what that program says as it ends, or the person types or clicks in between, isn't left
/// among their own commands.
pub(crate) struct Kept(());

impl Kept {
    /// Takes the terminal to another screen, blank, with nothing typed shown.
    pub(crate) fn new() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let kept = Self(());
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            terminal::Clear(terminal::ClearType::All),
            cursor::MoveTo(0, 0)
        )?;
        Ok(kept)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        restore();
    }
}

/// Gives the terminal back as it was: the person's screen, their cursor, keys as lines.
fn restore() {
    let mut out = io::stdout();
    // Each is undone even if another fails: nothing more can be done about one that does.
    let _ = clicks(&mut out, false);
    let _ = execute!(out, cursor::Show, LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
}

/// Clicks reported (`on`) or not: presses only, in SGR's form.
#[cfg(unix)]
struct Clicks(bool);

#[cfg(unix)]
impl crossterm::Command for Clicks {
    fn write_ansi(&self, f: &mut impl std::fmt::Write) -> std::fmt::Result {
        f.write_str(if self.0 {
            "\x1b[?1000h\x1b[?1006h"
        } else {
            "\x1b[?1000l\x1b[?1006l"
        })
    }
}

/// Turns clicks on or off.
#[cfg(unix)]
fn clicks(out: &mut impl Write, on: bool) -> io::Result<()> {
    execute!(out, Clicks(on))
}

/// Turns clicks on or off: Windows' console reports them as events of its own.
#[cfg(windows)]
fn clicks(out: &mut impl Write, on: bool) -> io::Result<()> {
    if on {
        execute!(out, event::EnableMouseCapture)
    } else {
        execute!(out, event::DisableMouseCapture)
    }
}
