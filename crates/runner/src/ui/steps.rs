//! The set-up checklist: each step shows a spinner while it runs, then ✓, or ✗ if it stops the
//! run. Lines printed meanwhile (`say`) go above the spinner. With no terminal it prints plain
//! lines: ✓ and what was done. indicatif draws the spinners, as it does cargo's neighbours' (uv,
//! rustup): the same on macOS, Linux and Windows.

use std::fmt;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use console::Term;
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressState, ProgressStyle};
use ratatui::text::Line;

use super::colors::Look;
use super::look::{AMBER, GREEN, MUTED, RED, beside, marks, paint};
use super::sheep::standing;
use super::wrap::fitted;

/// How long each of the spinner's frames shows.
const TICK: Duration = Duration::from_millis(80);
/// From when a step says how long it has run: it's slow, not stuck.
const SLOW: Duration = Duration::from_secs(3);

/// The terminal a checklist draws its spinners on. Made anew each time: while the person is asked
/// something, the spinners have none.
pub(super) type Target = Arc<dyn Fn() -> ProgressDrawTarget + Send + Sync>;

/// What's running, and whether it shows.
#[derive(Default)]
struct Running {
    /// The steps running, newest last: an id each, and its spinner.
    steps: Vec<(u64, ProgressBar)>,
    /// The next step's id.
    next: u64,
    /// How many are holding the spinners (asking the person something).
    held: usize,
}

/// A checklist, printing to a terminal (with a target for its spinners) or not (plain lines).
#[derive(Clone)]
pub(crate) struct Checklist {
    /// Where its lines go.
    out: Arc<Mutex<Box<dyn Write + Send>>>,
    /// Its spinners' terminal, if a person looks at it.
    target: Option<Target>,
    /// Its spinners.
    bars: MultiProgress,
    /// What's running.
    running: Arc<Mutex<Running>>,
    /// How that terminal shows colors.
    look: Look,
}

impl fmt::Debug for Checklist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checklist")
            .field("live", &self.target.is_some())
            .field("look", &self.look)
            .finish_non_exhaustive()
    }
}

impl Checklist {
    /// A checklist printing its lines to `out`, and its spinners to `target`.
    pub(crate) fn new(out: Box<dyn Write + Send>, target: Option<Target>, look: Look) -> Self {
        let on = target
            .as_ref()
            .map_or_else(ProgressDrawTarget::hidden, |t| t());
        Self {
            out: Arc::new(Mutex::new(out)),
            target,
            bars: MultiProgress::with_draw_target(on),
            running: Arc::default(),
            look,
        }
    }

    /// `text` colored here.
    fn paint(&self, text: &str, color: ratatui::style::Color) -> String {
        self.look.ansi(&Line::from(paint(text, color)))
    }

    /// Starts a step: its spinner turns until it's done.
    pub(crate) fn step(&self, text: &str) -> Step {
        let mut running = lock(&self.running);
        let id = running.next;
        running.next += 1;
        if self.target.is_some() {
            let bar = ProgressBar::with_draw_target(None, ProgressDrawTarget::hidden())
                .with_style(style(self.look))
                .with_message(text.to_string());
            let bar = self.bars.add(bar);
            bar.enable_steady_tick(TICK);
            running.steps.push((id, bar));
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
        let bar = {
            let mut running = lock(&self.running);
            let at = running.steps.iter().position(|(i, _)| *i == id);
            at.map(|at| running.steps.remove(at).1)
        };
        if let Some(bar) = &bar {
            bar.finish_and_clear();
            self.bars.remove(bar);
        }
        let (tick, cross) = (marks().tick, marks().cross);
        match (end, bar) {
            (End::Done(done), _) => self.say(&format!("  {} {done}", self.paint(tick, GREEN))),
            (End::Failed, Some(bar)) => {
                self.say(&format!("  {} {}", self.paint(cross, RED), bar.message()));
            }
            (End::Failed, None) | (End::Unsaid, _) => {}
        }
    }

    /// Runs `f` with the spinners off the screen, for something else that uses the terminal: a
    /// question, a sign-in. The step it stopped stays on its line, with a dot.
    pub(crate) fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let stopped = {
            let mut running = lock(&self.running);
            running.held += 1;
            let newest = running.steps.last().map(|(_, bar)| bar.message());
            (running.held == 1).then_some(newest)
        };
        if let Some(newest) = stopped {
            let _ = self.bars.clear();
            self.bars.set_draw_target(ProgressDrawTarget::hidden());
            if let Some(text) = newest {
                self.say(&format!("  {} {text}", self.paint("·", AMBER)));
            }
        }
        let _held = Held(self);
        f()
    }

    /// Prints a line, above the spinners: on more than one where the terminal is narrower.
    pub(crate) fn say(&self, text: &str) {
        if self.target.is_some() {
            self.put(&format!("{}\n", fitted(text, &Term::stdout())));
        } else {
            self.put(&format!("{text}\n"));
        }
    }

    /// Prints `text` as it is, with no new line: a question's prompt, while held.
    pub(crate) fn put(&self, text: &str) {
        self.bars.suspend(|| {
            let mut out = lock(&self.out);
            // The person's terminal: nothing to do if it's gone.
            let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
        });
    }

    /// Lines with colors, as this checklist prints them.
    pub(crate) fn say_lines(&self, lines: &[Line<'static>], trim: bool) {
        for line in lines {
            let text = self.look.ansi(line);
            let text = if trim { text.trim_end() } else { &text };
            self.put(&format!("{text}\n"));
        }
    }

    /// The sheep, with `lines` beside it; where it isn't a terminal, the lines alone.
    pub(crate) fn banner(&self, lines: &[Line<'static>]) {
        if self.target.is_some() {
            self.say_lines(&beside(&standing(self.look), lines), false);
        } else {
            self.say_lines(lines, true);
        }
    }
}

/// What's in `mutex`, even if a thread panicked holding it.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a step looks while it runs: its spinner, its words and, once it's slow, how long it has
/// run.
fn style(look: Look) -> ProgressStyle {
    let frames: Vec<String> = marks()
        .spinner
        .iter()
        .map(|frame| look.ansi(&Line::from(paint(*frame, AMBER))))
        .collect();
    let frames: Vec<&str> = frames.iter().map(String::as_str).collect();
    let time = move |state: &ProgressState, out: &mut dyn fmt::Write| {
        if state.elapsed() >= SLOW {
            let time = format!(" {}", took(state.elapsed()));
            let _ = out.write_str(&look.ansi(&Line::from(paint(time, MUTED))));
        }
    };
    ProgressStyle::with_template("  {spinner} {msg}…{time}")
        .unwrap_or_else(|_| ProgressStyle::default_spinner())
        .tick_strings(&frames)
        .with_key("time", time)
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

/// Holds the spinners until dropped.
struct Held<'a>(&'a Checklist);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut running = lock(&self.0.running);
        running.held = running.held.saturating_sub(1);
        if let Some(target) = self.0.target.as_ref().filter(|_| running.held == 0) {
            self.0.bars.set_draw_target(target());
        }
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
