//! The set-up checklist: each step shows a spinner while it runs, then ✓, or ✗ if it stops the
//! run. Lines printed meanwhile (`say`) clear the spinner's line first, and the spinner draws
//! again under them. With no terminal it prints plain lines: ✓ and what was done.

use std::fmt;
use std::io::Write;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ratatui::text::{Line, Span};

use super::look::{AMBER, GREEN, Look, MUTED, RED, beside, clip, paint};
use super::sheep::standing;

/// The spinner's frames.
const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// How long each frame shows.
const TICK: Duration = Duration::from_millis(80);
/// From when a step says how long it has run: it's slow, not stuck.
const SLOW: Duration = Duration::from_secs(3);

/// What the checklist shares with its spinner.
struct Inner {
    /// Where it prints.
    out: Box<dyn Write + Send>,
    /// The steps running, newest last: an id each, its words, and since when.
    steps: Vec<(u64, String, Instant)>,
    /// The next step's id.
    next: u64,
    /// How many are holding the spinner (asking the person something).
    held: usize,
    /// Whether the spinner's line is on the screen.
    drawn: bool,
    /// Which spinner may draw: a spinner whose turn is over stops.
    turn: u64,
    /// The spinner, while a step runs.
    spinner: Option<JoinHandle<()>>,
}

impl Inner {
    /// Takes the spinner's line off the screen.
    fn clear(&mut self) {
        if self.drawn {
            self.put("\r\x1b[K");
            self.drawn = false;
        }
    }

    /// Prints `text` as it is.
    fn put(&mut self, text: &str) {
        // The person's terminal: nothing to do if it's gone.
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }
}

/// A checklist, printing to a terminal (`live`: spinners) or not (plain lines).
#[derive(Clone)]
pub(crate) struct Checklist {
    /// What it shares with its spinner.
    inner: Arc<Mutex<Inner>>,
    /// Whether it prints to a terminal a person looks at.
    live: bool,
    /// How that terminal shows colors.
    look: Look,
}

impl fmt::Debug for Checklist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checklist")
            .field("live", &self.live)
            .field("look", &self.look)
            .finish_non_exhaustive()
    }
}

impl Checklist {
    /// A checklist printing to `out`.
    pub(crate) fn new(out: Box<dyn Write + Send>, live: bool, look: Look) -> Self {
        let inner = Inner {
            out,
            steps: Vec::new(),
            next: 0,
            held: 0,
            drawn: false,
            turn: 0,
            spinner: None,
        };
        Self {
            inner: Arc::new(Mutex::new(inner)),
            live,
            look,
        }
    }

    /// Its shared state. A thread that panicked holding it left nothing half-done that matters.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    /// `text` colored here.
    fn paint(&self, text: &str, color: ratatui::style::Color) -> String {
        self.look.ansi(&Line::from(paint(text, color)))
    }

    /// Starts a step: its spinner turns until it's done.
    pub(crate) fn step(&self, text: &str) -> Step {
        let mut inner = self.lock();
        let id = inner.next;
        inner.next += 1;
        if self.live {
            inner.steps.push((id, text.to_string(), Instant::now()));
            if inner.spinner.is_none() {
                inner.turn += 1;
                let (shared, look, turn) = (Arc::clone(&self.inner), self.look, inner.turn);
                // Without a thread of its own, the step shows no spinner, only its ✓ or ✗.
                inner.spinner = thread::Builder::new()
                    .name("spinner".into())
                    .spawn(move || spin(&shared, look, turn))
                    .ok();
            }
        }
        Step {
            list: self.clone(),
            id,
            #[cfg(test)]
            text: text.to_string(),
            over: false,
        }
    }

    /// Ends step `id`, with ✓ and what was done, ✗ and its words, or nothing.
    fn end(&self, id: u64, end: &End) {
        let spinner = {
            let mut inner = self.lock();
            let at = inner.steps.iter().position(|(i, ..)| *i == id);
            let last = at.map(|at| inner.steps.remove(at).1);
            inner.clear();
            let line = match (end, last) {
                (End::Done(done), _) => Some((self.paint("✓", GREEN), (*done).to_string())),
                (End::Failed, Some(last)) => Some((self.paint("✗", RED), last)),
                (End::Failed, None) | (End::Unsaid, _) => None,
            };
            if let Some((mark, words)) = line {
                inner.put(&format!("  {mark} {words}\n"));
            }
            if inner.steps.is_empty() {
                inner.turn += 1;
                inner.spinner.take()
            } else {
                None
            }
        };
        if let Some(spinner) = spinner {
            let _ = spinner.join(); // it stops at its next frame
        }
    }

    /// Runs `f` with the spinner stopped, for something else that uses the terminal: a
    /// question, a sign-in. The step it stopped stays on its line, with a dot.
    pub(crate) fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        {
            let mut inner = self.lock();
            inner.held += 1;
            let text = inner.steps.last().map(|(_, t, _)| t.clone());
            if let Some(text) = text.filter(|_| inner.held == 1) {
                inner.clear();
                let line = format!("  {} {text}\n", self.paint("·", AMBER));
                inner.put(&line);
            }
        }
        let _held = Held(self);
        f()
    }

    /// Prints a line, keeping the spinner tidy.
    pub(crate) fn say(&self, text: &str) {
        let mut inner = self.lock();
        inner.clear();
        inner.put(&format!("{text}\n"));
    }

    /// Prints `text` as it is, with no new line: a question's prompt, while held.
    pub(crate) fn put(&self, text: &str) {
        let mut inner = self.lock();
        inner.clear();
        inner.put(text);
    }

    /// Lines with colors, as this checklist prints them.
    pub(crate) fn say_lines(&self, lines: &[Line<'static>], trim: bool) {
        let mut inner = self.lock();
        inner.clear();
        for line in lines {
            let text = self.look.ansi(line);
            let text = if trim { text.trim_end() } else { &text };
            inner.put(&format!("{text}\n"));
        }
    }

    /// The sheep, with `lines` beside it; where it isn't a terminal, the lines alone.
    pub(crate) fn banner(&self, lines: &[Line<'static>]) {
        if self.live {
            self.say_lines(&beside(&standing(), lines), false);
        } else {
            self.say_lines(lines, true);
        }
    }
}

/// The shared state, even if a thread panicked holding it.
fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The spinner: draws the newest step's line every tick, unless held, until its turn is over.
fn spin(inner: &Mutex<Inner>, look: Look, turn: u64) {
    let mut i = 0;
    loop {
        {
            let mut shared = lock(inner);
            if shared.turn != turn {
                return;
            }
            let Some((_, text, since)) = shared.steps.last() else {
                return;
            };
            if shared.held == 0 {
                let line = look.ansi(&turning(text, i, since.elapsed(), columns()));
                shared.put(&format!("\r{line}\x1b[K"));
                shared.drawn = true;
            }
        }
        i += 1;
        thread::sleep(TICK);
    }
}

/// The spinner's line at tick `i`: `text`, which has run for `time`, cut to fit a terminal of `cols`
/// columns with one to spare. The terminal would wrap a longer line, and each tick would then draw
/// over its last row only, and leave the others behind.
pub(super) fn turning(text: &str, i: usize, time: Duration, cols: usize) -> Line<'static> {
    let time = if time < SLOW {
        String::new()
    } else {
        format!(" {}", took(time))
    };
    let mut spans = vec![
        Span::raw("  "),
        paint(SPIN[i % SPIN.len()], AMBER),
        Span::raw(" "),
    ];
    let room = cols.saturating_sub(5 + time.len());
    spans.extend(clip(&Line::from(format!("{text}…")), room).spans);
    if !time.is_empty() {
        spans.push(paint(time, MUTED));
    }
    clip(&Line::from(spans), cols.saturating_sub(1))
}

/// How many columns the terminal has now, or any number where it doesn't say.
fn columns() -> usize {
    crossterm::terminal::size()
        .ok()
        .map(|(cols, _)| usize::from(cols))
        .filter(|cols| *cols > 0)
        .unwrap_or(usize::MAX)
}

/// How long something took, in a few letters: "12s", "1m 5s".
pub(crate) fn took(time: Duration) -> String {
    let s = time.as_secs();
    if s < 60 {
        format!("{s}s")
    } else {
        format!("{}m {}s", s / 60, s % 60)
    }
}

/// How a step ends.
enum End<'a> {
    /// Done: ✓ and these words.
    Done(&'a str),
    /// Not done: ✗ and the words it had.
    Failed,
    /// Its line goes, and leaves none.
    Unsaid,
}

/// Holds the spinner until dropped.
struct Held<'a>(&'a Checklist);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut inner = self.0.lock();
        inner.held = inner.held.saturating_sub(1);
    }
}

/// A line of the checklist: it spins while its work runs, then shows ✓ (done) or ✗ (dropped
/// without being done).
#[derive(Debug)]
pub(crate) struct Step {
    /// Its checklist.
    list: Checklist,
    /// Its id there.
    id: u64,
    /// Its words while it runs, for tests: the checklist has them too.
    #[cfg(test)]
    text: String,
    /// Whether it's done.
    over: bool,
}

impl Step {
    /// The step is done, as it said. (The runner says each step's end in its own words.)
    #[cfg(test)]
    pub(crate) fn done(mut self) {
        self.over = true;
        self.list.end(self.id, &End::Done(&self.text));
    }

    /// The step is done, in these words instead.
    pub(crate) fn done_as(mut self, text: &str) {
        self.over = true;
        self.list.end(self.id, &End::Done(text));
    }

    /// The step is over, with nothing to say of it: it took no time.
    pub(crate) fn unsaid(mut self) {
        self.over = true;
        self.list.end(self.id, &End::Unsaid);
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        if !self.over {
            self.list.end(self.id, &End::Failed);
        }
    }
}
