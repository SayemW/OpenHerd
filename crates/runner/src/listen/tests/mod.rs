//! Checks of the agents' terminals and listeners, many ported from
//! `runner/tests/listener_check.py` and the listener's part of `runner/tests/windows_check.py`. Nothing real runs: a fake OpenHerd answers on 127.0.0.1
//! (`stub`), a stand-in answers for Docker and the box (`fake_box`), each test has a state folder
//! of its own, and time is a test clock that moves only when something waits.

mod asked;
mod closing;
mod commands;
mod goodbye;
mod hearing;
mod here;
mod listening;
mod process;
mod quoting;
mod restart;
mod saying;
mod spent;
mod strays;
mod stub;
mod typing;
mod waiting;
mod work;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::clock::{self, Fake};
use crate::agents::Meta;
use crate::run::{BOX, Out, WORK, said};

/// The agent most checks are about, in project `p` on `site`.
fn meta(site: &str) -> Meta {
    Meta {
        name: "quick-otter-12".into(),
        agent: "claude".into(),
        project: "p".into(),
        site: site.into(),
        session: "s".into(),
        ..Meta::default()
    }
}

/// The box as a test has it: which terminals run and what they show, and what ran.
#[derive(Default)]
struct Boxed {
    /// Each running terminal's screen, by agent.
    screens: HashMap<String, String>,
    /// Seconds since someone pressed a key in a window that shows a terminal; None when no window
    /// shows it.
    quiet: Option<i64>,
    /// A look, and the screen every terminal shows from then on.
    draws: Option<(usize, &'static str)>,
    /// A key, and the screen every terminal shows once it's pressed.
    after_key: Option<(&'static str, &'static str)>,
    /// What an agent's wake-at file holds.
    wake_at: String,
    /// What an agent asked its person.
    question: String,
    /// What an agent's folder holds as its key.
    token: String,
    /// The box's processes, as `Procs::look` reads them.
    procs: String,
    /// Whether Docker says the box runs.
    up: bool,
    /// Every program run, with its arguments.
    ran: Vec<Vec<String>>,
    /// Looks at terminals so far.
    looks: usize,
    /// What happens at a look: the first, the second… (raising `gone` ends a listening loop).
    raise: Vec<(usize, Box<dyn Fn() + Send>)>,
    /// When each program ran, by the test's clock.
    times: Vec<f64>,
}

/// A box, shared with its stand-in.
type Shared = Arc<Mutex<Boxed>>;

impl Boxed {
    /// What a command in the box (after `docker exec … openherd-box`) did.
    fn in_box(&mut self, rest: &[&str]) -> Out {
        match rest {
            ["sh", "-c", script, "sh", name] if script.contains("<<screen>>") => {
                self.looks += 1;
                for (at, then) in &self.raise {
                    if *at == self.looks {
                        then();
                    }
                }
                if let Some((_, then)) = self.draws.filter(|(at, _)| *at == self.looks) {
                    self.screens.insert((*name).to_string(), then.to_string());
                }
                let clients = self
                    .quiet
                    .map_or(String::new(), |q| format!("{}\n", 1000 - q));
                let screen = self.screens.get(*name).map_or("<<off>>\n", String::as_str);
                said(&format!("1000\n{clients}<<screen>>\n{screen}"))
            }
            ["sh", "-c", script, "sh", mark, WORK] if script.contains("list-sessions") => {
                let screens = self.screens.iter();
                let all: Vec<String> = screens
                    .map(|(name, screen)| {
                        format!("{mark}{name}\n{screen}{mark}\n{}", self.question)
                    })
                    .collect();
                said(&all.concat())
            }
            ["tmux", "send-keys", "-t", name, key]
            | ["tmux", "send-keys", "-t", name, "--", key] => {
                if let Some((_, then)) = self.after_key.filter(|(k, _)| k == key) {
                    self.screens.insert((*name).to_string(), then.to_string());
                }
                said("")
            }
            ["sh", "-c", script] if script.contains("<<ps>>") => said(&self.procs),
            ["cat", file] if file.ends_with("wake-at") => said(&self.wake_at),
            ["cat", file] if file.ends_with("token") => said(&self.token),
            ["sh", "-c", script, "sh", _, WORK] if script.contains("asked()") => {
                said(&self.question)
            }
            ["rm", "-f", file] if file.ends_with("question") => {
                self.question.clear();
                said("")
            }
            ["rm", "-f", file] if file.ends_with("wake-at") => {
                self.wake_at.clear();
                said("")
            }
            _ => said(""),
        }
    }

    /// What a program did.
    fn answer(&mut self, args: &[&str]) -> Out {
        self.ran
            .push(args.iter().map(ToString::to_string).collect());
        self.times.push(clock::now());
        if let ["docker", "exec", rest @ ..] = args
            && let Some(at) = rest.iter().position(|a| *a == BOX)
        {
            return self.in_box(&rest[at + 1..]);
        }
        if let ["docker", "inspect", ..] = args {
            return said(if self.up { "true\n" } else { "false\n" });
        }
        said("")
    }

    /// The commands run that hold all of `words`.
    fn ran_with(&self, words: &[&str]) -> Vec<Vec<String>> {
        self.ran
            .iter()
            .filter(|args| words.iter().all(|w| args.iter().any(|a| a == w)))
            .cloned()
            .collect()
    }

    /// When each line was typed into a terminal.
    fn typed_at(&self) -> Vec<f64> {
        let typing = |args: &Vec<String>| args.iter().any(|a| a == "-l");
        self.ran
            .iter()
            .zip(&self.times)
            .filter(|(args, _)| typing(args))
            .map(|(_, at)| *at)
            .collect()
    }

    /// The lines typed into terminals.
    fn typed(&self) -> Vec<String> {
        self.ran_with(&["send-keys", "-l"])
            .iter()
            .filter_map(|args| args.last().cloned())
            .collect()
    }
}

/// A box with these terminals running, showing these screens, someone last typing long ago.
fn boxed(screens: &[(&str, &str)]) -> Shared {
    Arc::new(Mutex::new(Boxed {
        screens: screens
            .iter()
            .map(|(name, screen)| ((*name).to_string(), (*screen).to_string()))
            .collect(),
        quiet: Some(600),
        up: true,
        ..Boxed::default()
    }))
}

/// Runs `f` with `the_box` standing in for Docker, and a test clock that reads `at`.
fn in_test<T>(the_box: &Shared, at: f64, f: impl FnOnce() -> T) -> T {
    let shared = Arc::clone(the_box);
    let fake = Box::new(move |args: &[&str], _: Option<&str>| shared.lock().unwrap().answer(args));
    crate::run::with_fake(fake, || clock::on(Fake::at(at), f))
}

/// An idle Claude Code's screen.
const IDLE: &str = "╭────╮\n│ > \n╰────╯\n  ? for shortcuts\n";
/// A working Claude Code's screen.
const BUSY: &str = "✻ Thinking… (12s · esc to interrupt)\n╭────╮\n│ > \n╰────╯\n";
/// `OpenCode` once its free usage ran out, retrying: busy, as its terminal showed in the box.
const RAN_OUT: &str = "  ┃  Build auto · Big Pickle OpenCode\n   ⬝⬝⬝⬝■■■■ Free usage exceeded, \
                       subscribe to Go [retrying in 1h 12m attempt #1]      esc interrupt    • \
                       OpenCode 1.19.6\n";
/// Claude Code asking its person to allow a command.
const ASKS: &str =
    " Bash command\n   rm -rf build\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n";
