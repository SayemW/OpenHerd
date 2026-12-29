//! The listener (`openherd listen`): it listens to OpenHerd for the agent and types a fixed
//! line into its terminal when messages come for it (the agent reads them itself), or at the time
//! it asked for. How it takes the agent off its project is in `parting`.

use std::sync::Arc;

use super::asked::asked;
use super::clock::{self, Flag};
use super::hearing::{
    CALM, Heard, Note, QUIET, REMIND, TAKES_LINES, direct_allowed, look_gap, start_hearing,
    wakes_at, what_to_say,
};
use super::kept::Kept;
use super::process::{beat, hold};
use super::restart::reopen_seen;
use super::spent::{Out, spent};
use super::terminal::{asking, look, tell_asking, type_in, working};
use super::waiting::told_at;
use super::when::{clock_time, utc_hour_minute, wake_at};
use crate::agents::{Meta, agent_key, load_meta, meta_file};
use crate::run::{WAKE_AT, WORK, in_box};

/// Seconds the person's app has to answer a question it heard of, before the person hears too.
const ANSWERS: f64 = 600.0;

/// What the listener hears with: what the listening thread found, whether it stopped, and where
/// both write what they do.
#[derive(Clone)]
pub(crate) struct Ears {
    /// What the listening thread found.
    pub(crate) heard: Arc<Heard>,
    /// Raised once listening stops.
    pub(crate) gone: Arc<Flag>,
    /// The listener's log.
    pub(crate) note: Note,
}

impl Ears {
    /// Ears that write to `note`.
    pub(crate) fn new(note: Note) -> Self {
        Self {
            heard: Arc::default(),
            gone: Arc::default(),
            note,
        }
    }

    /// Writes a line to the listener's log.
    pub(crate) fn note(&self, text: &str) {
        (self.note)(text);
    }
}

/// The agent's terminal, as the listener just saw it.
#[derive(Debug)]
pub(crate) struct Sight {
    /// What it shows; None when it isn't running.
    pub(crate) screen: Option<String>,
    /// Seconds since someone pressed a key in it.
    pub(crate) quiet: f64,
    /// Whether the agent works, or its CLI asks its person something.
    pub(crate) busy: bool,
    /// What its CLI asks its person, if anything.
    pub(crate) question: Option<String>,
    /// Whether its app says its usage has run out.
    pub(crate) spent: bool,
}

/// The listening loop's state.
pub(crate) struct Listener {
    /// The agent.
    pub(crate) meta: Meta,
    /// Its OpenHerd key.
    pub(crate) token: String,
    /// What it hears with.
    pub(crate) ears: Ears,
    /// The time the agent asked to be woken at, and when to read it again.
    timer: (Option<f64>, f64),
    /// Wakes in a row for messages only in threads it follows.
    streak: usize,
    /// When it was last woken.
    pub(super) last_wake: f64,
    /// Whether the log said when it will be told of messages that wait.
    held: bool,
    /// The newest message it was told of.
    told_upto: Option<i64>,
    /// Whether it was reminded of those once.
    reminded: bool,
    /// When each line about messages for it itself came, this last hour.
    told_direct: Vec<f64>,
    /// The screen last looked at, and when it last changed.
    seen: (Option<String>, f64),
    /// The question its CLI asked its person, already told of.
    pub(crate) asked: Option<String>,
    /// What it asked its person itself (`openherd ask`), and whether they were told.
    question: (Option<String>, bool),
    /// Its app, once it says its usage has run out.
    pub(super) out: Option<Out>,
    /// What of that is kept for the next listener.
    pub(super) kept: Option<Kept>,
}

impl Listener {
    /// A listener for the agent, with its key, hearing with `ears`.
    pub(crate) fn new(meta: Meta, token: String, ears: Ears) -> Self {
        Self {
            meta,
            token,
            ears,
            timer: (None, 0.0),
            streak: 0,
            last_wake: 0.0,
            held: false,
            told_upto: None,
            reminded: false,
            told_direct: Vec::new(),
            seen: (None, clock::now()),
            asked: None,
            question: (None, false),
            out: None,
            kept: None,
        }
    }

    /// Listens until the agent leaves, or its record is gone.
    pub(crate) fn run(&mut self) {
        let name = self.meta.name.clone();
        while !self.ears.gone.is_set() && meta_file(&name).exists() {
            beat(&name);
            if self.leaves() {
                break;
            }
            self.step();
        }
    }

    /// One look at the agent's terminal: its app reopened if that's due, else a line typed if one
    /// is due; then a pause.
    fn step(&mut self) {
        if clock::now() > self.timer.1 {
            self.timer = (wake_at(&self.meta), clock::now() + 20.0);
            self.tell_question();
        }
        let sight = self.look();
        let due = self.timer.0.is_some_and(|t| t <= clock::now());
        if !reopen_seen(&self.meta, &sight, &self.ears) {
            self.type_due(&sight, due);
        }
        let heard = &self.ears.heard;
        let gap = look_gap(clock::now() - self.seen.1, heard.new.is_set() || due);
        if heard.new.is_set() {
            clock::sleep(gap);
        } else {
            clock::wait(&heard.new, gap);
        }
    }

    /// Tells the person that the agent asked them something, once. An app of theirs that looks
    /// after it (`openherd wait`) has had this long to hear of it first, and then has
    /// [`ANSWERS`] seconds to answer: it may ask the person itself, or have been closed since.
    fn tell_question(&mut self) {
        let name = &self.meta.name;
        let asks = asked(name);
        let new = asks != self.question.0;
        if let Some(asks) = &asks
            && !new
            && !self.question.1
            && told_at(name, asks).is_none_or(|at| clock::now() - at >= ANSWERS)
        {
            self.ears.note(&format!("{name} asks its person something"));
            tell_asking(name);
            self.question.1 = true;
        }
        if new {
            self.question = (asks, false);
        }
    }

    /// Types the line that's due, if any: about messages, or the time the agent asked for (`due`).
    fn type_due(&mut self, sight: &Sight, due: bool) {
        let now = clock::now();
        if now - self.last_wake > CALM {
            self.streak = 0;
        }
        let mut line = self.messages_line(sight, now);
        if line.is_none() && due && !sight.busy && sight.quiet >= QUIET {
            line = Some(self.timer_line());
        }
        if line.is_none() {
            line = self.out_line(sight, now);
        }
        if let Some(line) = line {
            self.type_line(&line, sight);
        }
    }

    /// Looks at the agent's terminal, and tells its person when its CLI asks them something.
    fn look(&mut self) -> Sight {
        let name = &self.meta.name;
        let (screen, quiet) = look(name);
        if screen != self.seen.0 {
            self.seen = (screen.clone(), clock::now());
        }
        let question = screen.as_deref().and_then(asking);
        let busy = screen.as_deref().is_some_and(|s| working(&self.meta, s)) || question.is_some();
        if let Some(q) = &question
            && self.asked.as_ref() != Some(q)
        {
            self.ears.note(&format!(
                "{name} asks its person to choose ({q}); typing nothing until it's answered"
            ));
            tell_asking(name);
        }
        self.asked.clone_from(&question);
        self.usage(screen.as_deref().and_then(|s| spent(&self.meta, s)));
        Sight {
            screen,
            quiet,
            busy,
            question,
            spent: self.out.is_some(),
        }
    }

    /// The line about the messages that wait, if it's time for one and the terminal may be typed
    /// into: no one types in it, its CLI asks its person nothing, and it's idle, or it's a CLI
    /// that keeps a line typed while it works. One out of usage hears seldom (`try_again`), and never
    /// while it retries: the lines would pile up.
    fn messages_line(&mut self, sight: &Sight, now: f64) -> Option<String> {
        if sight.spent && !self.try_again(now) {
            return None;
        }
        let heard = Arc::clone(&self.ears.heard);
        let takes = sight.screen.is_some()
            && !sight.spent
            && TAKES_LINES.contains(&self.meta.agent.as_str());
        let typable = sight.quiet >= QUIET && sight.question.is_none() && (!sight.busy || takes);
        let direct = heard.direct.is_set() && direct_allowed(&self.told_direct, now);
        let at = wakes_at(direct, self.streak, self.last_wake);
        let ready = heard.new.is_set() && now >= at;
        if heard.new.is_set() && !ready && !self.held {
            self.held = true;
            let (name, at) = (&self.meta.name, clock_time(at));
            let what = if direct {
                "for"
            } else {
                "only in threads followed by"
            };
            self.ears
                .note(&format!("new messages {what} {name}; telling it at {at}"));
        }
        let remind = self.told_upto.is_some()
            && !self.reminded
            && !sight.busy
            && now - self.last_wake >= REMIND;
        if !((ready || remind) && typable) {
            return None;
        }
        heard.clear();
        self.held = false;
        let since = if remind { None } else { self.told_upto };
        let (line, told_upto) = what_to_say(&self.meta, &self.token, since);
        self.told_upto = told_upto;
        if line.is_some() {
            self.streak += usize::from(!direct);
            (self.last_wake, self.reminded) = (now, remind);
            if direct {
                self.told_direct.retain(|t| *t > now - 3600.0);
                self.told_direct.push(now);
            }
        } else if self.told_upto.is_none() {
            let name = &self.meta.name;
            self.ears.note(&format!(
                "{name} read its new messages itself; typing nothing"
            ));
        }
        line
    }

    /// The line for the time the agent asked to be woken at, which is then forgotten.
    fn timer_line(&mut self) -> String {
        let name = &self.meta.name;
        in_box(&["rm", "-f", &format!("{WORK}/{name}/{WAKE_AT}")], None);
        self.timer.0 = None;
        format!(
            "[OpenHerd runner] It's {} UTC: the time you set in {WAKE_AT}.",
            utc_hour_minute(clock::now())
        )
    }

    /// Types `line` into the agent's terminal, starting it again if it isn't running.
    fn type_line(&self, line: &str, sight: &Sight) {
        let name = &self.meta.name;
        if sight.screen.is_some() {
            type_in(&self.meta, line);
            let busy = if sight.busy { "busy " } else { "" };
            self.ears
                .note(&format!("typed into {name}'s {busy}terminal: {line}"));
            return;
        }
        match crate::sandbox::launch(&self.meta, Some(line)) {
            Ok(()) => self
                .ears
                .note(&format!("started {name}'s terminal again with: {line}")),
            Err(e) => self.ears.note(&format!(
                "couldn't start {name}'s terminal again: {}",
                crate::fail::said(&e)
            )),
        }
    }
}

/// Before the agent signs up, only watches for a question for its person: its key, once it has
/// one, and the last question told of.
fn wait_for_key(meta: &mut Meta) -> (String, Option<String>) {
    let mut asked = None;
    loop {
        beat(&meta.name);
        let token = agent_key(meta);
        let question = look(&meta.name).0.as_deref().and_then(asking);
        if question.is_some() && question != asked {
            tell_asking(&meta.name);
        }
        asked = question;
        if let Some(token) = token {
            return (token, asked);
        }
        clock::sleep(5.0);
    }
}

/// Listens to OpenHerd for the agent, typing a line into its terminal when messages wait for it,
/// until it leaves.
pub(crate) fn listen(name: &str) -> anyhow::Result<()> {
    // Read while the listener has one thread: some systems can't read it safely later.
    super::when::local_offset();
    let note: Note = Arc::new(|text: &str| println!("{} {text}", clock_time(clock::now())));
    let Some(_lock) = hold(name)? else {
        note(&format!("another listener runs for {name}"));
        return Ok(());
    };
    // One listener a day looks for a newer OpenHerd and the box's apps' age; each minute, one
    // starts OpenHerd's own update when it's due.
    std::thread::spawn(crate::update::watch);
    let mut meta = load_meta(name)?;
    let (token, asked) = wait_for_key(&mut meta);
    let mut listener = Listener::new(meta, token, Ears::new(note));
    listener.asked = asked;
    listener.take_up();
    start_hearing(&listener.meta, &listener.token, &listener.ears);
    let project = &listener.meta.project;
    listener
        .ears
        .note(&format!("listening for {name} in {project}"));
    listener.run();
    listener.tidy();
    Ok(())
}
