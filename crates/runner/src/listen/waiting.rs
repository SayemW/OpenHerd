//! `openherd wait NAME`: waits until the agent needs someone, says what for, and ends. The
//! person's own app runs it in the background for the agent it looks after, and wakes when it
//! ends, or in Codex by what it puts in the chat (`/setup.md`): so each hears of its own agent
//! alone. An agent needs someone when it asks something (`openherd ask`, or its app's own menu),
//! its usage has run out, its terminal stopped, or it stands still at work. And once an hour, if
//! its terminal changed, it's time to look at it.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::clock;
use super::codex::Chat;
use super::here::state;
use super::spent::spent;
use super::terminal::{Seen, looks, tail};
use crate::agents::{Meta, meta_file};
use crate::paths::path;
use crate::sandbox::may_use_docker;
use crate::ui::{self, State};

/// Seconds between looks.
const LOOK: f64 = 5.0;
/// Seconds between two looks that mean the computer slept: nothing went on meanwhile.
const SLEPT: f64 = 60.0;
/// Seconds between looks its person's app is asked to take, and before it hears again of a
/// question no one answered.
const HOUR: f64 = 3600.0;
/// Seconds an agent at work may show nothing new before it counts as stuck: every app counts the
/// seconds, or turns something, while it works.
const STILL: f64 = 600.0;
/// Seconds a need read from the screen has to last: words an agent writes can look like one, and
/// pass.
const LASTS: f64 = 15.0;
/// The same for a terminal that stopped, which a restart brings back.
const GONE: f64 = 120.0;

/// What an agent needs someone for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Need {
    /// It asked its person this (`openherd ask`).
    Question(String),
    /// Its app asks something in its terminal.
    Menu(String),
    /// Its app's usage has run out: what the app says of it.
    Usage(String),
    /// Its terminal stopped.
    Stopped,
    /// It's at work, and its terminal hasn't changed for [`STILL`] seconds.
    Still,
}

/// What `wait` said last of an agent, kept between waits: it says each thing once.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Told {
    /// The need it told of, while that lasts.
    need: Option<String>,
    /// When it last said anything.
    at: f64,
    /// The terminal then.
    screen: u64,
}

impl Told {
    /// The file that keeps it.
    fn file(name: &str) -> PathBuf {
        path(&["agents", &format!("{name}.told")])
    }

    /// What's kept of the agent; from now, if nothing is.
    fn of(name: &str) -> Self {
        let kept = std::fs::read(Self::file(name)).ok();
        kept.and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_else(|| {
                let new = Self {
                    at: clock::now(),
                    ..Self::default()
                };
                new.keep(name);
                new
            })
    }

    /// Keeps it. If it can't be, the next wait may say the same again.
    fn keep(&self, name: &str) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = std::fs::write(Self::file(name), text);
        }
    }
}

/// When the person's app heard of this question of the agent's, if it did.
pub(super) fn told_at(name: &str, question: &str) -> Option<f64> {
    let told = Told::of(name);
    (told.need == Some(Need::Question(question.into()).key())).then_some(told.at)
}

/// The file that keeps what `wait` said of the agent.
pub(crate) fn told_file(name: &str) -> PathBuf {
    Told::file(name)
}

impl Need {
    /// What the agent needs now, by its terminal; standing still aside.
    fn now(meta: &Meta, seen: Option<&Seen>) -> Option<Self> {
        match state(meta, seen) {
            State::Asking(asks) => Some(match seen.and_then(|s| s.question.clone()) {
                Some(question) => Self::Question(question),
                None => Self::Menu(asks),
            }),
            State::OutOfUsage(_) => {
                let out = seen.and_then(|s| spent(meta, &s.screen));
                Some(Self::Usage(out.map_or_default(|o| o.said())))
            }
            State::Stopped => Some(Self::Stopped),
            _ => None,
        }
    }

    /// What tells it from another.
    fn key(&self) -> String {
        format!("{self:?}")
    }

    /// Seconds it has to last before it's told.
    fn lasts(&self) -> f64 {
        match self {
            Self::Question(_) | Self::Still => 0.0,
            Self::Menu(_) | Self::Usage(_) => LASTS,
            Self::Stopped => GONE,
        }
    }

    /// Whether someone has to answer, so it's told again after an hour.
    fn waits(&self) -> bool {
        matches!(self, Self::Question(_) | Self::Menu(_))
    }

    /// What `wait` says of it, for the agent `name`, whose terminal ends with `end`.
    fn said(&self, name: &str, end: &str) -> String {
        match self {
            Self::Question(asks) => format!(
                "{name} asks:\n{}\nAnswer it: openherd say {name} 'TEXT'",
                ui::quoted([asks.as_str()], 150)
            ),
            Self::Menu(_) => format!(
                "{name}'s app asks something in its terminal:\n{end}\nAnswer it with a key: \
                 openherd press {name} KEY"
            ),
            Self::Usage(said) => format!("{name}: {said}"),
            Self::Stopped => format!(
                "{name}'s terminal stopped. To start it again in its conversation, tell it \
                 something: openherd say {name} 'TEXT'"
            ),
            Self::Still => format!(
                "{name} is at work, but its terminal hasn't changed for {} minutes:\n{end}",
                STILL / 60.0
            ),
        }
    }
}

/// One wait: what it said before, and since when things are as they are.
struct Wait<'a> {
    /// The agent.
    meta: &'a Meta,
    /// What the last one said.
    told: Told,
    /// The need it has now, and since when.
    need: (Option<Need>, f64),
    /// The terminal, and when it last changed.
    screen: (u64, f64),
    /// When it last looked.
    looked: f64,
}

impl Wait<'_> {
    /// What there is to say of the agent as its terminal shows now, if anything.
    fn look(&mut self, seen: Option<&Seen>) -> Option<String> {
        let now = clock::now();
        let gap = now - self.looked;
        if gap > SLEPT {
            self.need.1 += gap;
            self.screen.1 += gap;
        }
        self.looked = now;
        let mut hasher = DefaultHasher::new();
        seen.map(|s| &s.screen).hash(&mut hasher);
        let screen = hasher.finish();
        if screen != self.screen.0 {
            self.screen = (screen, now);
        }
        let working = state(self.meta, seen) == State::Working;
        let still = working && now - self.screen.1 >= STILL;
        let need = Need::now(self.meta, seen).or(still.then_some(Need::Still));
        if need != self.need.0 {
            self.need = (need, now);
        }
        let hour = now - self.told.at >= HOUR;
        let end = tail(seen.map(|s| s.screen.as_str()), 15);
        let end = ui::quoted(end.iter().map(String::as_str), 150);
        let name = &self.meta.name;
        let said = match &self.need.0 {
            Some(need) if now - self.need.1 < need.lasts() => return None,
            Some(need) if self.told.need != Some(need.key()) || (hour && need.waits()) => {
                need.said(name, &end)
            }
            Some(_) => return None,
            None => {
                if self.told.need.take().is_some() {
                    self.told.keep(name);
                }
                let doing = if working {
                    "at work"
                } else {
                    "waiting for messages"
                };
                (hour && screen != self.told.screen).then(|| {
                    format!("Time for a look at {name}. It's {doing}, and needs nothing:\n{end}")
                })?
            }
        };
        self.told = Told {
            need: self.need.0.as_ref().map(Need::key),
            at: now,
            screen,
        };
        self.told.keep(name);
        Some(said)
    }
}

/// Waits until the agent needs someone, or it's time to look at it, and says so: here, and in the
/// Codex chat this command came from, if it did.
pub(crate) fn wait(meta: &Meta) -> anyhow::Result<()> {
    wait_for(meta, Chat::of_this_command().as_ref())
}

/// The same, for the agent in `chat`, if it's in one of Codex's.
pub(super) fn wait_for(meta: &Meta, chat: Option<&Chat>) -> anyhow::Result<()> {
    may_use_docker()?;
    if let Some(chat) = chat {
        chat.takes_messages()?;
    }
    let said = until(meta);
    ui::say(&said);
    let put = chat.map_or(Ok(()), |chat| chat.put(&said));
    if put.is_err() {
        // No one heard it: the next wait, or the computer's own notice, tells it.
        let _ = std::fs::remove_file(Told::file(&meta.name));
    }
    put
}

/// Waits: what there is to say of the agent then.
pub(super) fn until(meta: &Meta) -> String {
    let name = &meta.name;
    let mut wait = Wait {
        meta,
        told: Told::of(name),
        need: (None, clock::now()),
        screen: (0, clock::now()),
        looked: clock::now(),
    };
    while meta_file(name).exists() {
        if let Some(said) = wait.look(looks().get(name)) {
            return format!("{said}\n\nTo hear of it again: openherd wait {name}");
        }
        clock::sleep(LOOK);
    }
    let project = &meta.project;
    format!("{name} left {project}: there's nothing more to wait for.")
}
