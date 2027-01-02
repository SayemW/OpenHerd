//! Moving the sandbox between Docker and smolvm, with the agents' folders and conversations: when
//! the person says so (`openherd switch`), and back to Docker by itself when smolvm doesn't work
//! here. What it moves from stays as it was until the other runs, and is there to go back to.

use crate::agents::agents;
use crate::fail::{said, stop};
use crate::listen::{after_restart, before_restart};
use crate::paths::path;
use crate::run::BOX;
use crate::sandbox::{build, down, hold, need_docker, rest_docker, running, up, up_here};
use crate::ui;

use super::moving::{fits, move_files};
use super::{as_if, boxes, broken, on, program};

/// What the sandbox runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Engine {
    /// Containers.
    Docker,
    /// Small virtual machines, on Macs with Apple's chip.
    Smolvm,
}

impl Engine {
    /// The one it runs on now.
    fn now() -> Self {
        if on() { Self::Smolvm } else { Self::Docker }
    }

    /// Its name.
    const fn name(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Smolvm => "smolvm",
        }
    }

    /// Notes that the sandbox runs on it from now on: whole, or not at all.
    pub(super) fn note(self) -> std::io::Result<()> {
        let new = path(&["engine.new"]);
        std::fs::write(&new, self.name().to_lowercase())?;
        std::fs::rename(new, path(&["engine"]))
    }
}

/// Has the sandbox run on `to` from now on. It's made ready while the agents go on; then they stop,
/// their files move, and they start again in their conversations. If anything fails, it all stays
/// where it was.
pub(crate) fn switch(to: Engine) -> anyhow::Result<()> {
    if to == Engine::Smolvm && !super::possible() {
        return Err(stop!(
            "smolvm is an option on Macs with Apple's chip. Here, the sandbox runs on Docker."
        ));
    }
    let _no_update = crate::update::hold_off()?; // nor another switch: one at a time
    let from = Engine::now();
    if to == from {
        if to == Engine::Smolvm && !running(BOX) {
            program::fetch()?; // it may be missing, or an older one
        }
        ui::say(&format!("The sandbox runs on {} already.", to.name()));
        return Ok(());
    }
    ready(to)?;
    let _one = hold()?;
    if Engine::now() != from {
        return Err(stop!(
            "The sandbox moved to {} by itself meanwhile: `openherd doctor` says why.",
            Engine::now().name()
        ));
    }
    fits(from)?;
    if to == Engine::Smolvm {
        try_smolvm()?;
    }
    let before = before_restart();
    let started = move_files(from)
        .and_then(|()| Ok(to.note()?))
        .and_then(|()| up_here(None, false));
    // Moving the files stopped the sandbox: where it failed, the old one starts again.
    let stayed = match &started {
        Err(why) => stay(from, why),
        Ok(()) => Ok(()),
    };
    let back = after_restart(&before);
    started.map_err(|why| {
        stop!(
            "The sandbox stays on {}, with your agents' files as they were: {}",
            from.name(),
            said(&why)
        )
    })?;
    stayed.and(back)?;
    let _ = std::fs::remove_file(went_back()); // it's where the person wants it
    ui::say(&format!(
        "The sandbox runs on {} now, with your agents' folders and conversations. `openherd \
         switch {}` goes back.",
        to.name(),
        from.name().to_lowercase()
    ));
    match to {
        Engine::Docker => super::room::only_files(),
        Engine::Smolvm => rest_docker(),
    }
    Ok(())
}

/// Has the sandbox stay on `engine`, as moving it to the other failed (`why`). The agents' files
/// are there as they were: only copied. What ran on the other stops, and goes.
fn stay(engine: Engine, why: &anyhow::Error) -> anyhow::Result<()> {
    as_if(engine == Engine::Docker, || down(true));
    if engine == Engine::Docker {
        let _ = boxes::new_disk(); // the copy, which takes room
        if broken(why) {
            let _ = std::fs::write(went_back(), said(why));
        }
    }
    if Engine::now() != engine {
        engine.note()?;
    }
    if agents().is_empty() {
        return Ok(()); // nobody's sandbox ran
    }
    up(None, false)
}

/// Has all that `to` needs: its program, and the box's image.
fn ready(to: Engine) -> anyhow::Result<()> {
    as_if(to == Engine::Smolvm, || {
        if to == Engine::Smolvm {
            program::fetch()?;
        } else {
            need_docker()?;
        }
        build(None, false)?;
        Ok(())
    })
}

/// Starts the box on smolvm once, with an empty disk for the agents' files, while the agents work
/// on in Docker: smolvm unpacks the image then, and if it doesn't work here, nothing has stopped.
/// The caller holds the sandbox, which runs on Docker: this takes away any disk from before.
fn try_smolvm() -> anyhow::Result<()> {
    boxes::new_disk()?;
    let started = boxes::start_still();
    boxes::down();
    if started.is_err() {
        let _ = boxes::new_disk(); // an empty one
    }
    started
}

/// Goes back to Docker, since smolvm doesn't work here: `why`. The agents' files, which are on
/// smolvm's disk, come along. The caller holds the sandbox ([`hold`]).
pub(crate) fn fall_back(why: &anyhow::Error) -> anyhow::Result<()> {
    if !on() {
        return Ok(()); // it's there, and so are the files
    }
    let why = said(why);
    ui::say(&format!(
        "smolvm doesn't work here, so the sandbox goes back to Docker: {why}"
    ));
    ready(Engine::Docker).map_err(|docker| {
        stop!(
            "The sandbox can't start. smolvm doesn't work here: {why}\nAnd Docker, which it would \
             go back to, doesn't either: {}\nYour agents' files are kept. Once Docker works, \
             `openherd switch docker` moves them there.",
            said(&docker)
        )
    })?;
    fits(Engine::Smolvm)?;
    move_files(Engine::Smolvm)?;
    Engine::Docker.note()?;
    let _ = std::fs::write(went_back(), &why);
    ui::say(
        "The sandbox runs on Docker again, with your agents' folders and conversations. Tell the \
         person; `openherd switch smolvm` tries smolvm again.",
    );
    Ok(())
}

/// Where it's noted why the sandbox went back to Docker by itself.
fn went_back() -> std::path::PathBuf {
    path(&["smolvm", "why-not"])
}

/// Why the sandbox went back to Docker by itself, if it did.
pub(crate) fn why_not() -> Option<String> {
    std::fs::read_to_string(went_back()).ok()
}
