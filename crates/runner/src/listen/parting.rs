//! An agent's listener taking it off its project: once it left in its own words, or its person
//! asked it to leave without waiting for it (`ask_to_leave`).

use std::path::PathBuf;

use super::commands::take_off;
use super::goodbye::{FINISH_STEP, last_word, ready};
use super::listening::Listener;
use super::process::{beat, forget_files};
use super::strays::last_out;
use super::terminal::notify;
use crate::agents::{agent_key, load_meta, meta_file};
use crate::leaving::leave_project;
use crate::paths::{host_of, path};

/// The file that asks the agent's listener to take it off its project. It goes once the agent has
/// left, or its person opens it again meanwhile.
pub(crate) fn leave_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.leave")])
}

/// Asks the agent to leave its project, as `openherd leave` does, without waiting for it: its
/// listener has it finish its step and say its last word, takes it off, and tells the person.
pub(crate) fn ask_to_leave(name: &str) -> anyhow::Result<()> {
    let meta = load_meta(name)?;
    if agent_key(&meta).is_none() {
        // It never signed up: there's nothing to leave, or to listen to.
        return take_off(&meta).map(drop);
    }
    std::fs::write(leave_file(name), "")?;
    super::spawn_listener(name)
}

impl Listener {
    /// Has the agent leave its project, if its person asked for that: whether it left. It finishes
    /// its step (for up to `FINISH_STEP` seconds), hears it's leaving and may post a last message
    /// (`last_word`), and is taken off its project, at once if it can't answer (`ready`). It stays
    /// if its person opens it again while it finishes its step.
    pub(super) fn leaves(&self) -> bool {
        let (meta, left) = (&self.meta, &self.ears.heard.left);
        let (name, project) = (&meta.name, &meta.project);
        let asked = leave_file(name);
        if !asked.exists() {
            return false;
        }
        self.ears
            .note(&format!("{name} is asked to leave {project}"));
        // This takes minutes: it's still the agent's listener meanwhile.
        let listens = || beat(name);
        let ready = ready(meta, FINISH_STEP, &listens);
        if !asked.exists() {
            self.ears
                .note(&format!("{name} was opened again; it stays"));
            return false;
        }
        if let Err(why) = ready.and_then(|_| last_word(meta, &listens)) {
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

    /// Once the agent has left: tidies up as `openherd leave` would, and tells the person.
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
