//! How the runner looks in a terminal: the checklist set-up shows, the sheep, pickers, and Home
//! (the agent's page, with tabs at the bottom: F1 Home, F2 its CLI). Drawn with ratatui and
//! crossterm, so it works the same on macOS, Linux and Windows.
//!
//! Nothing here talks to Docker or OpenHerd: the runner passes in what to show, and acts on what
//! the person picks.
//!
//! Lines with colors are ratatui's [`Line`]s, made with [`paint`], [`bold`] and [`strong`].
//! Every line for the person goes through [`say`] (or [`say_lines`]), so the checklist's
//! spinner stays tidy.

mod colors;
mod home;
mod key;
mod look;
mod page;
mod pick;
mod screen;
mod sheep;
mod steps;
mod tabs;
#[cfg(test)]
mod tests;

use std::io::{self, BufRead};
use std::sync::{Arc, LazyLock};

use indicatif::ProgressDrawTarget;
use ratatui::style::Color;

pub(crate) use pick::{Ask, ask};
pub(crate) use screen::Kept;
pub(crate) use steps::{Step, took};
// Lines with colors, for the runner's other parts.
pub(crate) use {
    look::{beside, marks, paint, strong},
    page::ago,
    ratatui::text::{Line, Span},
};

/// What's the person's to act on.
pub(crate) const AMBER: Color = look::AMBER;
/// A link.
pub(crate) const LINK: Color = look::LINK;

/// The checklist on this terminal: every step, and every line said meanwhile.
static LIST: LazyLock<steps::Checklist> = LazyLock::new(|| {
    let spinners = look::shows().then(|| -> steps::Target { Arc::new(ProgressDrawTarget::stdout) });
    steps::Checklist::new(Box::new(io::stdout()), spinners, colors::Look::here())
});

/// Starts a line of the checklist.
pub(crate) fn step(text: &str) -> Step {
    LIST.step(text)
}

/// Runs `f` with the checklist's spinner paused, to ask the person something or show them a
/// longer text.
pub(crate) fn hold<T>(f: impl FnOnce() -> T) -> T {
    LIST.hold(f)
}

/// Prints a line for the person, keeping the checklist tidy.
pub(crate) fn say(text: &str) {
    LIST.say(text);
}

/// `lines` from an agent's terminal, quoted: each after a rule, and wrapped to fit the terminal with
/// a column to spare (to `most` characters where it isn't one), so the terminal wraps none.
pub(crate) fn quoted<'a>(lines: impl IntoIterator<Item = &'a str>, most: usize) -> String {
    let fits = crossterm::terminal::size()
        .ok()
        .filter(|_| std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .map_or(most, |(width, _)| {
            usize::from(width).saturating_sub(5).min(most)
        });
    quote_to(lines, fits)
}

/// `lines` quoted, each wrapped to `fits` characters.
fn quote_to<'a>(lines: impl IntoIterator<Item = &'a str>, fits: usize) -> String {
    let fits = fits.max(20);
    let mut out = Vec::new();
    for line in lines {
        wrap(line, fits, &mut out);
    }
    out.iter()
        .map(|line| format!("  │ {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `line` in lines of `fits` characters at most, onto `out`: broken at the last space in the
/// second half of a line, else where it must, and going on two columns in from where it began.
/// What's left of a rule or a frame, with no letter or digit, isn't worth a line.
fn wrap(line: &str, fits: usize, out: &mut Vec<String>) {
    let indent = " ".repeat((line.len() - line.trim_start().len() + 2).min(fits / 2));
    let mut rest: Vec<char> = line.trim_end().chars().collect();
    let mut lead = String::new();
    loop {
        let room = fits - lead.len();
        if rest.len() <= room {
            out.push(format!("{lead}{}", rest.iter().collect::<String>()));
            return;
        }
        let at = (room / 2..room)
            .rev()
            .find(|&i| rest[i] == ' ')
            .unwrap_or(room);
        let piece: String = rest[..at].iter().collect();
        out.push(format!("{lead}{}", piece.trim_end()));
        rest = rest[at..]
            .iter()
            .copied()
            .skip_while(|c| *c == ' ')
            .collect();
        if !rest.iter().any(|c| c.is_alphanumeric()) {
            return;
        }
        lead.clone_from(&indent);
    }
}

/// The sheep, with these lines (with colors) beside it. Where it isn't a terminal: the lines
/// alone.
pub(crate) fn banner_lines(lines: &[Line<'static>]) {
    LIST.banner(lines);
}

/// The sheep standing still: to show above a choice, with [`beside`].
pub(crate) fn sheep() -> Vec<Line<'static>> {
    sheep::standing(colors::Look::here())
}

/// Asks the person to pick one of `options` (↑↓, Enter; Esc goes back), with the sheep above if
/// `sheep`. None when they went back. `question` may be several lines: the first is in bold.
/// For other words under the options, or lines with colors, see [`ask`].
pub(crate) fn choose(question: &str, options: &[String], sheep: bool) -> Option<usize> {
    let mut asked = Ask::new(question, options);
    if sheep {
        asked.above = self::sheep();
    }
    ask(&asked)
}

/// Asks a yes-or-no question: Enter alone is yes. No where nobody's at the terminal.
pub(crate) fn yes(question: &str) -> bool {
    answer(&format!("{question} [Y/n] ")).is_some_and(|said| pick::said_yes(&said))
}

/// Asks before something that can't be undone: Enter alone is no, as where nobody's at the
/// terminal.
pub(crate) fn sure(question: &str) -> bool {
    answer(&format!("{question} [y/N] ")).is_some_and(|said| pick::said_sure(&said))
}

/// The line the person types after `prompt`; None where nobody's at the terminal.
fn answer(prompt: &str) -> Option<String> {
    hold(|| {
        if !crate::paths::tty() {
            return None;
        }
        // A program that was killed can leave a Windows console reading single keys, unseen:
        // there, this has it read lines again.
        let _ = crossterm::terminal::disable_raw_mode();
        LIST.put(prompt);
        let mut said = String::new();
        // Nothing read: the input ended, and no one answered.
        let read = io::stdin().lock().read_line(&mut said).ok()?;
        (read > 0).then_some(said)
    })
}

/// Shows Home until the person picks something. `now` is called about once a second, off the
/// drawing thread (Home keeps what it last showed if a call fails); `close` is the question
/// Ctrl-C asks, and its options: closing the window, and stopping the agent. Needs a terminal.
pub(crate) fn home<F>(now: F, close: (&str, &[String])) -> anyhow::Result<Picked>
where
    F: Fn() -> Now + Send + 'static,
{
    home::show(now, close)
}

/// What the agent is doing now, as Home shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// Its terminal is starting.
    Starting,
    /// It works; what its CLI says it does, if anything.
    Working(Option<String>),
    /// It waits for messages; when it last heard, if known.
    Waiting(Option<String>),
    /// Its CLI asks its person this. Home says only that its CLI asks something.
    Asking(String),
    /// Its app's usage has run out; when the app says it comes back, in its words, quoted.
    OutOfUsage(Option<String>),
    /// Its terminal stopped.
    Stopped,
    /// It left its project.
    Left,
}

impl State {
    /// The state in a word or a few, for a list of agents.
    pub(crate) fn words(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Working(_) => "working",
            Self::Waiting(_) => "waiting for messages",
            Self::Asking(_) => "needs you",
            Self::OutOfUsage(_) => "out of usage",
            Self::Stopped => "stopped",
            Self::Left => "left its project",
        }
    }
}

/// A message in the project, as Home lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    /// How long ago: "now", "5m", "2h", "3d" ([`ago`]).
    pub(crate) at: String,
    /// Who said it.
    pub(crate) who: String,
    /// What they said, on one line.
    pub(crate) text: String,
}

/// Another agent on this computer, as Home lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Other {
    /// Whether its terminal runs.
    pub(crate) running: bool,
    /// Its name.
    pub(crate) who: String,
    /// Its project, and its state in words.
    pub(crate) place: String,
}

/// What Home shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Now {
    /// The agent's name.
    pub(crate) name: String,
    /// Its CLI's name.
    pub(crate) cli: String,
    /// Its project.
    pub(crate) project: String,
    /// Its project's page.
    pub(crate) url: String,
    /// What it's doing.
    pub(crate) state: State,
    /// The project's latest messages, newest last.
    pub(crate) latest: Vec<Said>,
    /// The other agents here.
    pub(crate) others: Vec<Other>,
}

/// What the person picked on Home, or what ended it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picked {
    /// Show the agent's terminal (F2, Enter, or its tab).
    Watch,
    /// Close the window, and the agent works on (Ctrl-C, and the question's first option).
    Keep,
    /// Stop the agent (Ctrl-C, and the question's second option).
    Stop,
    /// The agent left its project.
    Left,
}
