//! An agent's terminal, live in the window: a program (`openherd box screen`, in the box) shows
//! it on its output, which is drawn here, and hears keys and the window's size on its input.

use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect, Size};
use ratatui::widgets::Widget;
use tui_term::widget::{Cursor, PseudoTerminal};
use vt100::Parser;

use super::colors::Look;
use crate::frames;

/// How long a program that can't show the terminal takes to say so.
const STARTS: Duration = Duration::from_secs(3);

/// What the terminal said besides what it shows.
#[derive(Debug, Default)]
struct Heard {
    /// What was copied in it, in base 64, for the person's clipboard.
    copied: Vec<String>,
}

impl vt100::Callbacks for Heard {
    fn copy_to_clipboard(&mut self, _: &mut vt100::Screen, _: &[u8], data: &[u8]) {
        self.copied.extend(String::from_utf8(data.to_vec()));
    }
}

/// An agent's terminal, as long as it's kept.
pub(crate) struct Live {
    /// The agent's name.
    pub(crate) name: String,
    /// Its screen.
    screen: Arc<Mutex<Parser<Heard>>>,
    /// Where keys and sizes go. Once it's gone, the program ends.
    input: Sender<Vec<u8>>,
    /// Whether the program ended.
    over: Arc<AtomicBool>,
    /// Whether it failed as it started: there was no terminal to show.
    failed: Arc<AtomicBool>,
    /// The size it has.
    size: Size,
}

impl Live {
    /// Shows `program`, started for a screen of `size`. `news` is called each time there's
    /// something new to draw.
    pub(crate) fn new(
        name: &str,
        mut program: Child,
        size: Size,
        news: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (Some(stdin), Some(mut stdout)) = (program.stdin.take(), program.stdout.take()) else {
            return Err(io::Error::other("its input and output aren't pipes"));
        };
        let heard = Parser::new_with_callbacks(size.height, size.width, 0, Heard::default());
        let screen = Arc::new(Mutex::new(heard));
        let over = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let began = Instant::now();
        let (input, typed) = mpsc::channel();
        // A thread of its own: a box that takes no more for a while never holds the window up.
        let _ = thread::Builder::new()
            .name("agent-keys".into())
            .spawn(move || send(&typed, stdin))?;
        let shown = Arc::clone(&screen);
        let (ended, badly) = (Arc::clone(&over), Arc::clone(&failed));
        let _ = thread::Builder::new()
            .name("agent-screen".into())
            .spawn(move || {
                let mut buf = vec![0; 1 << 16];
                while let Ok(n @ 1..) = stdout.read(&mut buf) {
                    held(&shown).process(&buf[..n]);
                    news();
                }
                let well = program.wait().is_ok_and(|status| status.success());
                badly.store(!well && began.elapsed() < STARTS, Ordering::Release);
                ended.store(true, Ordering::Release);
                news();
            })?;
        Ok(Self {
            name: name.to_string(),
            screen,
            input,
            over,
            failed,
            size,
        })
    }

    /// Whether the terminal is gone: its app quit, or the agent left.
    pub(crate) fn over(&self) -> bool {
        self.over.load(Ordering::Acquire)
    }

    /// Whether there was no terminal to show.
    pub(crate) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    /// Types `bytes` in it.
    pub(crate) fn type_in(&self, bytes: &[u8]) {
        // Once it ended, nothing hears keys.
        let _ = self.input.send(frames::keys(bytes));
    }

    /// Makes it `size`, if it isn't.
    pub(crate) fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            held(&self.screen)
                .screen_mut()
                .set_size(size.height, size.width);
            let _ = self.input.send(frames::size(size.width, size.height));
        }
    }

    /// What was copied in it since last asked, in base 64.
    pub(crate) fn copied(&self) -> Vec<String> {
        std::mem::take(&mut held(&self.screen).callbacks_mut().copied)
    }

    /// Draws it in `area`: where its cursor is, if it shows one.
    pub(crate) fn draw(&self, buf: &mut Buffer, area: Rect, look: Look) -> Option<Position> {
        let shown = held(&self.screen);
        let screen = shown.screen();
        PseudoTerminal::new(screen)
            .cursor(Cursor::default().visibility(false))
            .render(area, buf);
        for at in area.positions() {
            let cell = &mut buf[at];
            cell.fg = look.theirs(cell.fg);
            cell.bg = look.theirs(cell.bg);
        }
        let (row, col) = screen.cursor_position();
        let at = Position::new(area.x + col, area.y + row);
        (!screen.hide_cursor() && area.contains(at)).then_some(at)
    }
}

/// The screen, whatever a thread that held it did.
fn held(screen: &Mutex<Parser<Heard>>) -> MutexGuard<'_, Parser<Heard>> {
    screen.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes what's typed to the program, until the window shows it no more or the program ends.
fn send(typed: &Receiver<Vec<u8>>, mut stdin: ChildStdin) {
    for bytes in typed {
        if stdin
            .write_all(&bytes)
            .and_then(|()| stdin.flush())
            .is_err()
        {
            return;
        }
    }
}
