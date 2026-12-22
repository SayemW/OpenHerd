//! An agent's terminal, live in the window: a program (`openherd box screen`, in the box) shows
//! it on its output, which is drawn here, and hears keys and the window's size on its input.

use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::process::{Child, ChildStdin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Rect, Size};
use ratatui::style::{Color, Modifier, Style};
use vt100::Parser;

use super::colors::Look;
use super::joined::{Joined, flag_half};
use crate::frames;

/// How long a program that can't show the terminal takes to say so.
const STARTS: Duration = Duration::from_secs(3);
/// How much of what the program writes is read at once.
const READ: usize = 1 << 16;
/// How many such reads wait to be drawn. More wait in the program, so one that writes without end
/// never keeps the window from its person's keys.
const WAITING: usize = 4;

/// What the terminal said besides what it shows.
#[derive(Debug, Default)]
struct Heard {
    /// What was copied in it, in base 64, for the person's clipboard.
    copied: Vec<String>,
}

impl vt100::Callbacks for Heard {
    fn copy_to_clipboard(&mut self, _: &mut vt100::Screen, _: &[u8], data: &[u8]) {
        // Anything else would reach the person's terminal as it is.
        let base64 = |b: &u8| b.is_ascii_alphanumeric() || b"+/=".contains(b);
        if data.iter().all(base64) {
            self.copied.extend(String::from_utf8(data.to_vec()));
        }
    }
}

/// An agent's terminal, as long as it's kept.
pub(crate) struct Live {
    /// The agent's name.
    pub(crate) name: String,
    /// Its screen.
    screen: Parser<Heard>,
    /// What's written on it, with emoji as it can show them.
    joined: Joined,
    /// What the program wrote that isn't on the screen yet.
    output: Receiver<Vec<u8>>,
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
        let (rows, cols) = rows_and_cols(size);
        let screen = Parser::new_with_callbacks(rows, cols, 0, Heard::default());
        let over = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let began = Instant::now();
        let (input, typed) = mpsc::channel();
        // A thread of its own: a box that takes no more for a while never holds the window up.
        let _ = thread::Builder::new()
            .name("agent-keys".into())
            .spawn(move || send(&typed, stdin))?;
        let (written, output) = mpsc::sync_channel(WAITING);
        let (ended, badly) = (Arc::clone(&over), Arc::clone(&failed));
        let _ = thread::Builder::new()
            .name("agent-screen".into())
            .spawn(move || {
                let mut buf = vec![0; READ];
                while let Ok(n @ 1..) = stdout.read(&mut buf) {
                    if written.send(buf[..n].to_vec()).is_err() {
                        break; // the window shows it no more
                    }
                    news();
                }
                drop(stdout); // so a program still writing ends too
                let well = program.wait().is_ok_and(|status| status.success());
                badly.store(!well && began.elapsed() < STARTS, Ordering::Release);
                ended.store(true, Ordering::Release);
                news();
            })?;
        Ok(Self {
            name: name.to_string(),
            screen,
            joined: Joined::default(),
            output,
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

    /// Puts what the program wrote on its screen.
    pub(crate) fn take_in(&mut self) {
        for bytes in self.output.try_iter().take(WAITING) {
            self.screen.process(&self.joined.alone(&bytes));
        }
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
            let (rows, cols) = rows_and_cols(size);
            self.screen.set_size(rows, cols);
            let _ = self.input.send(frames::size(size.width, size.height));
        }
    }

    /// What was copied in it since last asked, in base 64.
    pub(crate) fn copied(&mut self) -> Vec<String> {
        std::mem::take(&mut self.screen.callbacks_mut().copied)
    }

    /// Draws it in `area`: where its cursor is, if it shows one.
    pub(crate) fn draw(&self, buf: &mut Buffer, area: Rect, look: Look) -> Option<Position> {
        let screen = self.screen.screen();
        for at in area.positions() {
            if let Some(cell) = screen.cell(at.y - area.y, at.x - area.x) {
                draw_cell(cell, &mut buf[at], look);
            }
            if at.x > area.x {
                draw_flag(buf, Position::new(at.x - 1, at.y), at);
            }
        }
        let (row, col) = screen.cursor_position();
        let at = Position::new(area.x + col, area.y + row);
        (!screen.hide_cursor() && area.contains(at)).then_some(at)
    }
}

/// Draws a cell of its screen as one of ours.
fn draw_cell(from: &vt100::Cell, to: &mut Cell, look: Look) {
    if from.has_contents() {
        to.set_symbol(from.contents());
    }
    let color = |c| {
        look.theirs(match c {
            vt100::Color::Default => Color::Reset,
            vt100::Color::Idx(i) => Color::Indexed(i),
            vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
        })
    };
    let modifiers = [
        (from.bold(), Modifier::BOLD),
        (from.dim(), Modifier::DIM),
        (from.italic(), Modifier::ITALIC),
        (from.underline(), Modifier::UNDERLINED),
        (from.inverse(), Modifier::REVERSED),
    ];
    let on = modifiers.into_iter().filter(|(on, _)| *on).map(|(_, m)| m);
    let style = Style::reset()
        .fg(color(from.fgcolor()))
        .bg(color(from.bgcolor()));
    to.set_style(style.add_modifier(on.collect()));
}

/// Draws a flag whose halves are at `first` and `second` as the one letter it is, two columns wide.
fn draw_flag(buf: &mut Buffer, first: Position, second: Position) {
    let half = |at: Position| {
        let mut letters = buf[at].symbol().chars();
        letters
            .next()
            .filter(|c| flag_half(*c) && letters.next().is_none())
    };
    if let (Some(a), Some(b)) = (half(first), half(second)) {
        buf[first].set_symbol(&String::from_iter([a, b]));
        buf[second].reset();
    }
}

/// A size as its screen takes it: at least 1 by 1.
fn rows_and_cols(size: Size) -> (NonZeroU16, NonZeroU16) {
    let some = |n| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
    (some(size.height), some(size.width))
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
