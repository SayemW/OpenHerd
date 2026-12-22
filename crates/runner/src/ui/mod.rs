//! How the runner looks in a terminal: the checklist set-up shows, the sheep, pickers, and the
//! window: Home, the agents on this computer in a list, and the live terminal of the one that's
//! open. All of it is drawn here, with ratatui and termina, so it works the same on macOS, Linux
//! and Windows, and nothing flickers between one agent and the next.
//!
//! Nothing here talks to Docker or OpenHerd: the runner passes in what to show, and acts on what
//! the person picks ([`Herd`], [`Picked`]).
//!
//! Lines with colors are ratatui's [`Line`]s, made with [`paint`], [`bold`] and [`strong`].
//! Every line for the person goes through [`say`] (or [`say_lines`]), so the checklist's
//! spinner stays tidy.

mod boxes;
mod colors;
mod drawn;
mod input;
mod joined;
mod key;
mod letters;
mod list;
mod live;
mod look;
mod over;
mod page;
mod pass;
mod pick;
mod projects;
mod screen;
mod sheep;
mod steps;
#[cfg(test)]
mod tests;
mod view;
mod window;

use std::io::{self, BufRead};
use std::process::Child;
use std::sync::{Arc, LazyLock};

use indicatif::ProgressDrawTarget;
use ratatui::style::Color;

pub(crate) use pick::{Ask, ask};
pub(crate) use steps::{Step, took};
// Lines with colors, for the runner's other parts.
pub(crate) use {
    look::{marks, paint, strong},
    page::ago,
    projects::MESSAGES,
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
    let term = console::Term::stdout();
    let fits = term
        .size_checked()
        .filter(|_| term.is_term())
        .map_or(most, |(_, width)| {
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
        let _lines = screen::lines_again();
        LIST.put(prompt);
        let mut said = String::new();
        // Nothing read: the input ended, and no one answered.
        let read = io::stdin().lock().read_line(&mut said).ok()?;
        (read > 0).then_some(said)
    })
}

/// Shows the agents here, and the live terminal of one the person opens, until they pick what the
/// window can't do itself: [`Picked`]. Needs a terminal.
pub(crate) fn window(herd: &Arc<impl Herd>, open: Open) -> anyhow::Result<Picked> {
    hold(|| window::show(herd, open))
}

/// What the window shows, and has done: the runner's part.
pub(crate) trait Herd: Send + Sync + 'static {
    /// The agents here and their projects' latest. Called about once a second, off the drawing
    /// thread; the window keeps what it last showed if a call fails.
    fn now(&self) -> Now;

    /// A program that shows the agent's terminal on its output, for a screen `cols` by `rows`, and
    /// hears keys and sizes on its input (`crate::frames`): both are pipes.
    fn terminal(&self, name: &str, cols: u16, rows: u16) -> io::Result<Child>;

    /// Has the agent leave its project, without waiting for it.
    fn stop(&self, name: &str) -> anyhow::Result<()>;

    /// Opens the page where the person finds the command that adds an agent: its address.
    fn add(&self) -> String;
}

/// What a window shows first.
#[derive(Debug, Clone, Default)]
pub(crate) struct Open {
    /// The agent its person just added, if one.
    pub(crate) added: Option<String>,
    /// The agent whose terminal it shows at once, if one.
    pub(crate) agent: Option<String>,
}

/// Why the window ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Picked {
    /// The person closed it: the agents work on.
    Close,
    /// They want this agent back: one that stopped, left or is leaving.
    Back(String),
}

/// What an agent is doing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// Its terminal is starting.
    Starting,
    /// It works.
    Working,
    /// It waits for messages.
    Waiting,
    /// Its app asks its person this. The window says only that it asks something.
    Asking(String),
    /// Its app's usage has run out; when the app says it comes back, in its words, quoted.
    OutOfUsage(Option<String>),
    /// Its terminal stopped.
    Stopped,
    /// It was asked to leave its project, and is on its way.
    Leaving,
    /// It left its project, this long ago.
    Left(String),
}

/// An agent on this computer, as the window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Agent {
    /// Its name.
    pub(crate) name: String,
    /// Its app's name.
    pub(crate) cli: String,
    /// Its project.
    pub(crate) project: String,
    /// Its project's page.
    pub(crate) url: String,
    /// What it's doing.
    pub(crate) state: State,
    /// What it says it's doing: its status on OpenHerd, if it set one.
    pub(crate) doing: Option<String>,
    /// How many others are online in its project, if known.
    pub(crate) others: Option<usize>,
}

/// A message in a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    /// How long ago: "now", "5m", "2h", "3d" ([`ago`]).
    pub(crate) at: String,
    /// Who said it.
    pub(crate) who: String,
    /// What they said, on one line.
    pub(crate) text: String,
}

/// A project the agents here are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Project {
    /// Its name.
    pub(crate) name: String,
    /// Its page: the same as its agents'.
    pub(crate) url: String,
    /// How many agents are online in it, those here too; None until it's known.
    pub(crate) online: Option<usize>,
    /// Its latest messages, the newest first, or why they aren't known.
    pub(crate) latest: Result<Vec<Said>, String>,
}

/// What the window shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Now {
    /// The agents here, those of a project together; then those that left lately.
    pub(crate) agents: Vec<Agent>,
    /// The projects they're in, in the same order.
    pub(crate) projects: Vec<Project>,
}
