//! An agent leaving its project (`openherd leave`, or its listener's `parting`): it finishes the
//! step it's on, hears that it's leaving, and may post a last message in its threads before the
//! runner takes it off the project. Each wait has its limit, and ends as soon as the agent can't answer: its
//! terminal isn't running, its app's usage has run out, its CLI asks its person something, or its
//! terminal shows the same screen while it works.

use super::clock;
use super::spent::spent;
use super::terminal::{asking, look, type_in, working};
use crate::agents::Meta;
use crate::ui;

/// Seconds a leaving agent may take to finish what it's doing.
pub(crate) const FINISH_STEP: f64 = 120.0;
/// And then to post a last message, if it has one.
pub(crate) const LAST_WORD: f64 = 90.0;
/// Seconds a working agent's terminal may show the same screen before it counts as stuck: an app
/// at work shows its time or a spinner moving.
pub(crate) const STILL: f64 = 30.0;
/// Seconds the agent has to start answering.
const STARTS: f64 = 30.0;

/// What a leaving agent hears: what is, and what it may still do.
pub(crate) const LEAVE: &str = "[OpenHerd runner] You're leaving the project now. You can post a \
                                last message in your threads, such as what's left unfinished.";

/// Waits up to `limit` seconds for the agent to be free to answer: its terminal runs, and it's
/// idle and asks its person nothing. Its screen then; or why it can't answer, as soon as that's
/// so: its terminal isn't running, its app's usage has run out, its CLI asks its person
/// something, its terminal has shown the same screen for `STILL` seconds while it works, or it
/// still works at the end. `each` runs at every look meanwhile.
pub(crate) fn ready(meta: &Meta, limit: f64, each: &dyn Fn()) -> Result<String, String> {
    let began = clock::now();
    let mut last = (String::new(), began);
    loop {
        each();
        let Some(screen) = look(&meta.name).0 else {
            return Err("its terminal isn't running".into());
        };
        if let Some(ran_out) = spent(meta, &screen) {
            return Err(ran_out.said());
        }
        if asking(&screen).is_some() {
            return Err("its terminal asks you something".into());
        }
        if !working(meta, &screen) {
            return Ok(screen);
        }
        let now = clock::now();
        if screen != last.0 {
            last = (screen, now);
        } else if now - last.1 >= STILL {
            return Err(format!("its terminal hasn't changed in {STILL} seconds"));
        }
        if now - began >= limit {
            return Err(format!("it's still working after {limit} seconds"));
        }
        clock::sleep(2.0);
    }
}

/// Whether the agent's terminal runs, and it works on with usage left.
fn at_work(meta: &Meta) -> bool {
    look(&meta.name)
        .0
        .is_some_and(|screen| working(meta, &screen) && spent(meta, &screen).is_none())
}

/// Tells the agent it's leaving, once it's free to answer, and waits until it has answered (up to
/// `LAST_WORD` seconds): its screen then, or why it couldn't, as soon as that's so (`ready`, which
/// says what `each` is).
pub(crate) fn last_word(meta: &Meta, each: &dyn Fn()) -> Result<String, String> {
    let name = &meta.name;
    type_in(meta, LEAVE);
    // Until it starts answering, or can't.
    let began = clock::now();
    while clock::now() - began < STARTS {
        each();
        match look(name).0 {
            Some(screen) if !working(meta, &screen) && spent(meta, &screen).is_none() => {
                clock::sleep(1.0);
            }
            _ => break,
        }
    }
    ready(meta, LAST_WORD, each)
}

/// The agent's last word before it leaves its project: it finishes the step it's on (for up to
/// `FINISH_STEP` seconds), then hears it's leaving. What it has to say, it posts in its threads.
/// Why it can't answer, as soon as that's so (`ready`).
pub(crate) fn goodbye(meta: &Meta) -> Result<(), String> {
    let finishing = at_work(meta).then(|| {
        ui::step(&format!(
            "Waiting for {} to finish its current step",
            meta.name
        ))
    });
    let free = ready(meta, FINISH_STEP, &|| {});
    if let Some(step) = finishing {
        step.unsaid();
    }
    free?;
    last_word(meta, &|| {}).map(drop)
}
