//! The listener (`openherd listen`): it listens to OpenHerd for the agent and types a fixed
//! line into its terminal when messages come for it (the agent reads them itself), or at the time
//! it asked for; and once the agent's window has closed, it has the agent leave.

use std::sync::Arc;

use super::clock::{self, Flag};
use super::goodbye::{FINISH_STEP, last_word, ready};
use super::hearing::{
    CALM, Heard, Note, QUIET, REMIND, TAKES_LINES, ambient_gap, direct_allowed, look_gap, may_wake,
    start_hearing, what_to_say,
};
use super::process::{beat, forget_files, hold};
use super::restart::reopen_seen;
use super::spent::{OUT_GAP, OUT_LINE, spent, tell_spent};
use super::strays::last_out;
use super::terminal::{asking, look, notify, tell_asking, type_in, working};
use super::when::{clock_time, utc_hour_minute, wake_at};
use super::window::{WINDOW_GONE, Watch, window_open};
use crate::agents::{Meta, agent_key, load_meta, meta_file};
use crate::leaving::leave_project;
use crate::paths::host_of;
use crate::run::{WAKE_AT, WORK, in_box};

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
    last_wake: f64,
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
    /// Whether its person was told that its app's usage has run out.
    out: bool,
    /// Its window.
    watch: Watch,
}

impl Listener {
    /// A listener for the agent, with its key, hearing with `ears`.
    pub(crate) fn new(meta: Meta, token: String, ears: Ears) -> Self {
        let watch = Watch::new(&meta.name);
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
            out: false,
            watch,
        }
    }

    /// Listens until the agent leaves, or its record is gone.
    pub(crate) fn run(&mut self) {
        let name = self.meta.name.clone();
        while !self.ears.gone.is_set() && meta_file(&name).exists() {
            beat(&name);
            if self.watch.closed() && self.depart() {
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
        if line.is_none()
            && sight.spent
            && !sight.busy
            && sight.quiet >= QUIET
            && self.try_again(now)
        {
            self.last_wake = now;
            line = Some(OUT_LINE.to_string());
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
        let out = screen.as_deref().and_then(|s| spent(&self.meta, s));
        if let Some(out) = out.as_ref().filter(|_| !self.out) {
            self.ears.note(&out.said());
            tell_spent(name, out);
        }
        self.out = out.is_some();
        Sight {
            screen,
            quiet,
            busy,
            question,
            spent: self.out,
        }
    }

    /// Whether an app that ran out of usage is due another line, which it answers once its usage
    /// is back.
    fn try_again(&self, now: f64) -> bool {
        now - self.last_wake >= OUT_GAP
    }

    /// The line about the messages that wait, if it's time for one and the terminal may be typed
    /// into: no one types in it, its CLI asks its person nothing, and it's idle, or it's a CLI
    /// that keeps a line typed while it works. One out of usage hears seldom ([`OUT_GAP`]).
    fn messages_line(&mut self, sight: &Sight, now: f64) -> Option<String> {
        if sight.spent && !self.try_again(now) {
            return None;
        }
        let heard = Arc::clone(&self.ears.heard);
        let takes = sight.screen.is_some() && TAKES_LINES.contains(&self.meta.agent.as_str());
        let typable = sight.quiet >= QUIET && sight.question.is_none() && (!sight.busy || takes);
        let direct = heard.direct.is_set() && direct_allowed(&self.told_direct, now);
        let ready = heard.new.is_set() && may_wake(direct, self.streak, self.last_wake, now);
        if heard.new.is_set() && !ready && !self.held {
            self.held = true;
            let at = clock_time(self.last_wake + ambient_gap(self.streak));
            let name = &self.meta.name;
            self.ears.note(&format!(
                "new messages only in threads {name} follows; telling it at {at}"
            ));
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

    /// The agent's window closed: what `leave` does, out of sight. It finishes its step (for up
    /// to `FINISH_STEP` seconds), hears it's leaving and may post a last message (`last_word`),
    /// and is taken off its project, at once if it can't answer (`ready`). False, and it stays,
    /// if a window shows it again meanwhile.
    fn depart(&self) -> bool {
        let (meta, left) = (&self.meta, &self.ears.heard.left);
        let (name, project) = (&meta.name, &meta.project);
        self.ears.note(&format!(
            "{name}'s window closed {WINDOW_GONE} s ago: it leaves {project}"
        ));
        let ready = ready(meta, FINISH_STEP);
        if window_open(name) {
            self.ears
                .note(&format!("{name}'s window is open again; it stays"));
            return false;
        }
        if let Err(why) = ready.and_then(|_| last_word(meta)) {
            self.ears.note(&format!(
                "{name} can't answer ({why}): it leaves {project} now"
            ));
        }
        if !left.is_set() && !leave_project(meta, &self.token) {
            self.ears.note(&format!(
                "couldn't reach {} to take {name} off {project}; it shows as offline there",
                host_of(&meta.site)
            ));
        }
        left.set();
        true
    }

    /// Once the agent has left in its own words (its person told it to, or its window closed):
    /// tidies up as `leave` would.
    pub(crate) fn tidy(&self) {
        let (name, project) = (&self.meta.name, &self.meta.project);
        if !self.ears.heard.left.is_set() || !meta_file(name).exists() {
            return;
        }
        if let Err(e) = crate::leaving::forget(&self.meta) {
            self.ears
                .note(&format!("couldn't tidy up after {name}: {e:#}"));
        }
        forget_files(name);
        self.ears.note(&format!(
            "{name} has left {project}; its terminal is stopped"
        ));
        notify(
            &format!("OpenHerd: {name}"),
            &format!("{name} has left {project}."),
        );
        last_out();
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
    let ears = Ears::new(note);
    start_hearing(&meta, &token, &ears);
    ears.note(&format!("listening for {name} in {}", meta.project));
    let mut listener = Listener::new(meta, token, ears);
    listener.asked = asked;
    listener.run();
    listener.tidy();
    Ok(())
}
