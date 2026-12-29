//! `say` and `press`: the person's words and keys, typed into an agent's terminal, and what the
//! terminal shows then. The person's own agent looks after the agents here with them
//! (`/setup.md`), so neither waits for long.

use super::asked::answered;
use super::clock;
use super::commands::{bring_back, wait_idle};
use super::hearing::TAKES_LINES;
use super::terminal::{asking, look, tail, type_in, working};
use crate::agents::Meta;
use crate::fail::stop;
use crate::run::in_box;
use crate::ui;

/// Seconds an agent whose app takes no line while it works gets to finish first.
const FREE: f64 = 600.0;
/// Seconds an agent gets to answer, before its terminal is shown as it is.
const ANSWERS: f64 = 60.0;
/// Seconds an idle terminal stays the same before it counts as the answer.
const SETTLED: f64 = 3.0;
/// Seconds an app gets to start, before its terminal can count as idle.
const STARTS: f64 = 10.0;
/// Seconds an app gets to take a key before the next one.
const KEY: f64 = 0.3;

/// Types the person's words into the agent's terminal, and shows its answer. An app that takes
/// lines while it works ([`TAKES_LINES`]) gets them at once, another one once it's idle.
pub(crate) fn say(meta: &Meta, text: &str) -> anyhow::Result<()> {
    let name = &meta.name;
    if look(name).0.is_none() {
        bring_back(meta)?;
        clock::sleep(3.0);
    }
    let takes = TAKES_LINES.contains(&meta.agent.as_str());
    if !takes && wait_idle(meta, FREE, 0.0).is_none() {
        return Err(stop!(
            "{name} has been working for 10 minutes, and its app takes a line only between \
             tasks. Try again later, or open it: openherd open {name}"
        ));
    }
    if look(name).0.as_deref().and_then(asking).is_some() {
        return Err(stop!(
            "{name} is asking you something in its terminal. See it: openherd logs {name}. \
             Answer it there (openherd open {name}), or with a key: openherd press {name} KEY"
        ));
    }
    type_in(meta, text);
    answered(name);
    show_answer(meta);
    Ok(())
}

/// Presses keys in the agent's terminal, one after the other, and shows what it makes of them.
/// Each is one of tmux's key names (Enter, Escape, Up, C-c), or a character.
pub(crate) fn press(meta: &Meta, keys: &[String]) -> anyhow::Result<()> {
    let name = &meta.name;
    if look(name).0.is_none() {
        return Err(stop!(
            "{name}'s terminal isn't running: openherd open {name}"
        ));
    }
    for key in keys {
        in_box(&["tmux", "send-keys", "-t", name, "--", key], None);
        clock::sleep(KEY);
    }
    show_answer(meta);
    Ok(())
}

/// Shows what a new agent makes of the first thing it heard, once its app has had time to start.
pub(crate) fn show_start(meta: &Meta) {
    clock::sleep(STARTS);
    show_answer(meta);
}

/// Shows the end of the agent's terminal once it has answered: it's idle and stays the same for
/// `SETTLED` seconds, or it asks its person something. After `ANSWERS` seconds, as it is, and
/// that the agent works on.
fn show_answer(meta: &Meta) {
    let name = &meta.name;
    let began = clock::now();
    let mut last = (String::new(), began);
    let mut answered = false;
    while !answered && clock::now() - began < ANSWERS {
        clock::sleep(1.0);
        let now = clock::now();
        let screen = look(name).0.unwrap_or_default();
        answered = asking(&screen).is_some()
            || (screen == last.0 && !working(meta, &screen) && now - last.1 >= SETTLED);
        if screen != last.0 {
            last = (screen, now);
        }
    }
    let lines = tail(Some(&last.0), 25);
    ui::say(&ui::quoted(lines.iter().map(String::as_str), 150));
    if !answered {
        ui::say(&format!(
            "{name} is still at it. See it again: openherd status, or openherd logs {name}"
        ));
    }
}
