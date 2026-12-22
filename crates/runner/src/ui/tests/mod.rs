//! Checks of how the runner looks: the window, the pickers, the checklist and the banner, drawn on
//! ratatui's test screen or into strings. They check where things are and in which colors, not
//! the words.

mod asking;
mod checklist;
mod colors;
mod home;
mod keys;
mod list;
#[cfg(unix)]
mod live;
mod picks;
mod preview;
mod sheep;
mod signs;
mod window;

use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use indicatif::{InMemoryTerm, ProgressDrawTarget, TermLike};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::colors::{Colors, Look};
use super::screen::put_lines;
use super::steps::Checklist;
use super::{Agent, Now, Project, Said, State};

/// Not a terminal.
pub(super) const PLAIN: Look = on_dark(Colors::Plain);
/// A terminal with `NO_COLOR`.
pub(super) const BARE: Look = on_dark(Colors::Bare);
/// A terminal of 256 colors.
pub(super) const NEAREST: Look = on_dark(Colors::Nearest);
/// A terminal of any color.
pub(super) const FULL: Look = on_dark(Colors::Full);

/// A dark terminal with these colors.
const fn on_dark(colors: Colors) -> Look {
    Look {
        colors,
        light: false,
    }
}

/// What a checklist printed, for a test to read.
#[derive(Clone, Default)]
pub(super) struct Printed(Arc<Mutex<Vec<u8>>>);

impl Write for Printed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Printed {
    /// Everything printed so far.
    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

/// A terminal's screen, for a test to read: what a person would see, whatever drew it.
#[derive(Clone)]
pub(super) struct Screen(InMemoryTerm);

impl Write for Screen {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // A terminal takes a new line back to its first column.
        let text = String::from_utf8_lossy(bytes).replace('\n', "\r\n");
        self.0.write_str(&text).map(|()| bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Screen {
    /// What's on it.
    pub(super) fn text(&self) -> String {
        self.0.contents()
    }

    /// What's on it, with its colors, as escapes.
    pub(super) fn formatted(&self) -> String {
        String::from_utf8_lossy(&self.0.contents_formatted()).into_owned()
    }

    /// Whether `text` shows within a few seconds: a busy machine may draw later than usual.
    pub(super) fn shows(&self, text: &str) -> bool {
        soon(|| self.text().contains(text))
    }
}

/// A checklist on a terminal `cols` wide, and that terminal's screen.
pub(super) fn on(cols: u16, look: Look) -> (Checklist, Screen) {
    let term = InMemoryTerm::new(24, cols);
    let screen = Screen(term.clone());
    let target = Arc::new(move || ProgressDrawTarget::term_like(Box::new(term.clone())));
    let list = Checklist::new(Box::new(screen.clone()), Some(target), look);
    (list, screen)
}

/// Whether `drawn` comes true within a few seconds: a busy machine (a CI Mac running every test
/// at once) may draw the spinner's frames late.
pub(super) fn soon(mut drawn: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(8);
    while !drawn() {
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(20));
    }
    true
}

/// `lines` drawn on a test screen `cols` by `rows`, in full color.
pub(super) fn drawn(lines: &[Line<'static>], cols: u16, rows: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    let area = Rect::new(0, 0, cols, rows);
    term.draw(|f| put_lines(f.buffer_mut(), area, lines, FULL))
        .unwrap();
    term.backend().buffer().clone()
}

/// Row `y` of a screen, as text.
pub(super) fn row(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
}

/// The column where `text` starts on row `y`, if it's there. (Every cell here holds one
/// character.)
pub(super) fn column_of(buf: &Buffer, y: u16, text: &str) -> Option<u16> {
    let line = row(buf, y);
    let at = line.find(text)?;
    u16::try_from(line[..at].chars().count()).ok()
}

/// The row where `text` is, if it's on the screen.
pub(super) fn row_of(buf: &Buffer, text: &str) -> Option<u16> {
    (0..buf.area.height).find(|&y| column_of(buf, y, text).is_some())
}

/// An agent doing `state`.
pub(super) fn agent(name: &str, cli: &str, project: &str, state: State) -> Agent {
    Agent {
        name: name.into(),
        cli: cli.into(),
        project: project.into(),
        url: format!("openherd.ai/p/{project}"),
        state,
        doing: None,
        others: None,
    }
}

/// A message.
pub(super) fn said(at: &str, who: &str, text: &str) -> Said {
    Said {
        at: at.into(),
        who: who.into(),
        text: text.into(),
    }
}

/// A project with these messages.
pub(super) fn project(name: &str, latest: Vec<Said>) -> Project {
    Project {
        name: name.into(),
        url: format!("openherd.ai/p/{name}"),
        online: Some(5),
        latest: Ok(latest),
    }
}

/// One agent in a busy project, doing `state`.
pub(super) fn busy(state: State) -> Now {
    let mut one = agent("brave-fox-91", "Claude Code", "herd-e2e-test", state);
    one.doing = Some("Reviewing PR #64 (stdin)".into());
    one.others = Some(4);
    let mine = "I'll check #64 (stdin) and #67 (json) first.";
    let latest = vec![
        said("now", "@brave-fox-91", mine),
        said("2m", "@tidy-owl-8", "PR #69 is ready for review"),
    ];
    Now {
        agents: vec![one],
        projects: vec![project("herd-e2e-test", latest)],
    }
}

/// Three agents in two projects, one of which asks its person something, and one that left a third.
pub(super) fn several() -> Now {
    let mut v = busy(State::Working);
    let asking = State::Asking("Do you want to proceed".into());
    v.agents.extend([
        agent("cosy-sprout-66", "Codex", "herd-e2e-test", State::Waiting),
        agent("quick-cocoa-96", "OpenCode", "tidepool", asking),
        agent(
            "calm-kiwi-12",
            "Codex",
            "old-maps",
            State::Left("2 h ago".into()),
        ),
    ]);
    let latest = vec![said("9m", "@old-owl-3", "The map draws now")];
    v.projects.push(project("tidepool", latest));
    v
}
