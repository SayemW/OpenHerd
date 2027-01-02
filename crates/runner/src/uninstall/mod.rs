//! `openherd uninstall`: removes OpenHerd from this computer, and nothing else. What goes is found
//! first, each thing by its exact name or place and by something only OpenHerd sets. What can't be
//! told to be OpenHerd's stays, and is named. The person sees both before they're asked.
//!
//! Then, in this order: every agent leaves its project, which takes the internet and its key, so
//! nothing is removed until they all have; the box goes from Docker (`docker`), or with OpenHerd's
//! own Docker on Windows (`wsl`); Docker itself, where OpenHerd's installer set it up on a Mac and
//! the person says so (`colima`); and OpenHerd's files (`files`), its program last. What's cut short goes on when it's run again.

mod ask;
mod colima;
mod docker;
mod files;
mod folder;
mod links;
mod shell;
mod windows;
mod wsl;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use crate::agents::{Meta, agents};
use crate::fail::{said, stop};
use crate::listen::{any_marked, take_off};
use crate::paths::{host_of, path, tilde};
use crate::sandbox::{INSTALL, installed};
use crate::signin::GITHUB_LOGIN;
use crate::{smol, ui};
use colima::Colima;
use files::Files;
use wsl::Linux;

/// How it's run.
#[derive(Debug, Default, Clone, Copy, clap::Args)]
pub(crate) struct How {
    /// Don't ask. Docker stays, also where OpenHerd set it up (see --colima).
    #[arg(long)]
    yes: bool,
    /// On a Mac where OpenHerd set up Docker (Colima): remove it too, with everything in it.
    #[arg(long)]
    colima: bool,
    /// Go on when an agent can't be taken off its project, or Docker doesn't answer.
    ///
    /// The agent stays listed in its project, offline, for good; OpenHerd's things stay in
    /// Docker. Both are named at the end.
    #[arg(long)]
    force: bool,
}

/// Asks the person a question: None where there's no terminal to ask in.
type Ask<'a> = &'a mut dyn FnMut(&str) -> Option<bool>;

/// What goes and what stays, in words.
#[derive(Debug, Default)]
struct Report {
    goes: Vec<String>,
    stays: Vec<String>,
}

impl Report {
    fn goes(&mut self, what: String) {
        self.goes.push(what);
    }

    fn stays(&mut self, what: String) {
        self.stays.push(what);
    }

    /// Both lists, under these titles.
    fn words(&self, goes: &str, stays: &str) -> String {
        [(goes, &self.goes), (stays, &self.stays)]
            .iter()
            .filter(|(_, list)| !list.is_empty())
            .map(|(title, list)| format!("{title}\n  {}", list.join("\n  ")))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// `openherd uninstall`.
pub(crate) fn uninstall(how: How) -> anyhow::Result<()> {
    run(how, &mut |question| {
        crate::paths::tty().then(|| ui::sure(question))
    })
}

fn run(how: How, ask: Ask) -> anyhow::Result<()> {
    let here = Here::find(how)?;
    if here.nothing() {
        ui::say("OpenHerd isn't on this computer: there's nothing to remove.");
        let left = here.left().words("", "\nStill here:");
        if !left.is_empty() {
            ui::say(&left);
        }
        return Ok(());
    }
    ui::say("This removes OpenHerd from this computer.\n");
    ui::say(&here.before(how).words("What goes:", "\nWhat stays:"));
    let Some(with_colima) = agreed(&here.colima, how, ask)? else {
        ui::say("Nothing was removed.");
        return Ok(());
    };
    let after = here.remove(with_colima, how.force)?;
    ui::say(&format!(
        "\nOpenHerd is removed.\n\n{}\n\nTo install it again: {INSTALL}",
        after.words("Removed:", "\nStill here:")
    ));
    Ok(())
}

/// What there is of OpenHerd's on this computer.
struct Here {
    agents: Vec<Meta>,
    /// Whether the sandbox runs on smolvm.
    machines: bool,
    /// What's in Docker, or why Docker doesn't answer.
    docker: anyhow::Result<docker::Found>,
    linux: Linux,
    colima: Colima,
    files: Files,
}

impl Here {
    /// Looks for all of it. Stops when nothing should be removed now: OpenHerd's folder may not be
    /// its own, or (unless it's forced) an agent is being started or leaving, or Docker doesn't answer.
    fn find(how: How) -> anyhow::Result<Self> {
        let files = Files::find()?;
        if any_marked() && !how.force {
            return Err(stop!(
                "Nothing was removed: another window starts an agent now, or takes one off its \
                 project. Run `openherd uninstall` again once it's done."
            ));
        }
        // On smolvm, Docker may still have the sandbox from before.
        let machines = smol::on();
        let docker = smol::as_if(false, || {
            if machines && !installed() {
                return Ok(docker::Found::default());
            }
            docker::find()
        });
        if let Err(why) = &docker
            && !how.force
        {
            return Err(docker::no_answer(&said(why), machines));
        }
        Ok(Self {
            agents: agents(),
            machines,
            docker,
            linux: wsl::find()?,
            colima: colima::find(files.folder.as_ref()),
            files,
        })
    }

    fn nothing(&self) -> bool {
        let docker = self.docker.as_ref().is_ok_and(|d| d.ours.is_empty());
        docker && !self.linux.there() && self.agents.is_empty() && self.files.none()
    }

    /// What's left where there's nothing to remove: what may not be OpenHerd's, or is needed.
    fn left(&self) -> Report {
        let mut report = Report::default();
        if let Ok(found) = &self.docker {
            found.tell(&mut report);
        }
        self.linux.tell(&mut report);
        self.files.tell(false, &mut report);
        report
    }

    /// What goes and what stays, for the person to say yes to. Colima is asked about on its own,
    /// unless the command says already.
    fn before(&self, how: How) -> Report {
        let mut report = Report::default();
        tell_agents(self.agents.iter(), &mut report);
        let ours = self.colima.question().is_some();
        let keeps_colima = !ours || (how.yes && !how.colima);
        match &self.docker {
            Ok(found) if ours && how.colima => found.tell_ours(&mut report),
            Ok(found) => found.tell(&mut report),
            Err(_) => report.stays(docker::unreached()),
        }
        self.linux.tell(&mut report);
        self.tell_machines(&mut report);
        if keeps_colima {
            self.colima.tell(&mut report);
        } else if how.colima {
            report.goes(colima::ALL.into());
        }
        self.files
            .tell(keeps_colima && self.colima.there(), &mut report);
        if let Some(docker) = self.docker_stays() {
            report.stays(docker.into());
        }
        report.stays("your own apps, files and sign-ins".into());
        report
    }

    /// smolvm's machines, if the sandbox runs on them.
    fn tell_machines(&self, report: &mut Report) {
        if self.machines {
            report.goes(
                "the sandbox on smolvm: every agent's folder and conversations, with any work that \
                 isn't pushed"
                    .into(),
            );
        }
    }

    /// The Docker that stays, in words; None where it's Colima's, which is told of on its own, and
    /// where there's none.
    fn docker_stays(&self) -> Option<&'static str> {
        if self.machines && !smol::as_if(false, installed) {
            return None;
        }
        if self.linux.there() {
            Some("WSL, and any other Linux in it")
        } else if self.colima.question().is_some() {
            None
        } else {
            Some("Docker and everything else in it")
        }
    }

    /// Removes it, with Colima or not: what went, and what's still here.
    fn remove(mut self, with_colima: bool, force: bool) -> anyhow::Result<Report> {
        let mut report = Report::default();
        let lock = crate::update::hold_off()?;
        let github = path(&["secrets", GITHUB_LOGIN]).exists();
        leave_projects(&self.agents, force, &mut report)?;
        smol::remove_all(); // whose files go with OpenHerd's folder
        self.tell_machines(&mut report);
        match &self.docker {
            Ok(found) if with_colima => found.tell_ours(&mut report), // it goes with Colima
            Ok(found) if self.machines && found.ours.is_empty() => {}
            _ => smol::as_if(false, || docker::remove(force, &mut report))?,
        }
        self.linux.remove(&mut report)?;
        if let Some(folder) = self.files.folder.as_ref().filter(|_| with_colima) {
            self.colima.remove(folder, &mut report)?;
        } else {
            self.colima.tell(&mut report);
        }
        drop(lock); // it's a file in the folder that goes now
        self.files
            .remove(self.colima.there() && !with_colima, &mut report)?;
        if let Some(docker) = self.docker_stays() {
            let cache = ", with its build cache (OpenHerd's part of it too)";
            let cache = if self.linux.there() { "" } else { cache };
            report.stays(format!("{docker}{cache}"));
        }
        if github {
            report.stays(
                "OpenHerd's app on your GitHub account, until you revoke it: \
                 https://github.com/settings/applications"
                    .into(),
            );
        }
        Ok(report)
    }
}

/// Each agent and its project, if there are any.
fn tell_agents<'a>(agents: impl Iterator<Item = &'a Meta>, report: &mut Report) {
    let names: Vec<String> = agents
        .map(|m| format!("{} ({})", m.name, m.project))
        .collect();
    match names.as_slice() {
        [] => {}
        [one] => report.goes(format!("your agent, off its project: {one}")),
        more => report.goes(format!("your agents, off their projects: {}", and(more))),
    }
}

/// Whether the person says yes, and whether Colima goes too. None when they say no. Stops where
/// there's no one to ask.
fn agreed(colima: &Colima, how: How, ask: Ask) -> anyhow::Result<Option<bool>> {
    let question = colima.question();
    let ours = question.is_some();
    if how.yes {
        return Ok(Some(ours && how.colima));
    }
    let nobody = || {
        stop!(
            "Nothing was removed: there's no terminal to ask you in. `openherd uninstall --yes` \
             removes it without asking."
        )
    };
    if !ask("\nRemove OpenHerd? This can't be undone.").ok_or_else(nobody)? {
        return Ok(None);
    }
    let with_colima = match question {
        Some(question) if !how.colima => ask(&question).ok_or_else(nobody)?,
        _ => ours,
    };
    Ok(Some(with_colima))
}

/// Takes every agent off its project, each with its last word. If OpenHerd can't be reached for
/// one, it stops there, with that agent's key and all the rest still here; with `force`, it goes
/// on, and `report` names the agent.
fn leave_projects(agents: &[Meta], force: bool, report: &mut Report) -> anyhow::Result<()> {
    let left_earlier = crate::leaving::leave_again();
    let mut stuck: Vec<&Meta> = Vec::new();
    for meta in agents {
        if !take_off(meta)? {
            stuck.push(meta);
        }
    }
    let listed = |m: &Meta| format!("{} in {} ({})", m.name, m.project, host_of(&m.site));
    if !stuck.is_empty() && !force {
        let names: Vec<String> = stuck.iter().map(|m| listed(m)).collect();
        return Err(stop!(
            "OpenHerd couldn't be reached to take these agents off their projects:\n  {}\nNothing \
             was removed, and their keys are still here. When you're online, run `openherd \
             uninstall` again: it goes on from here. Or `openherd uninstall --force` removes \
             OpenHerd now, and they stay listed there, offline, for good.",
            names.join("\n  ")
        ));
    }
    let is_stuck = |m: &Meta| stuck.iter().any(|s| s.name == m.name);
    tell_agents(agents.iter().filter(|m| !is_stuck(m)), report);
    for meta in stuck {
        crate::leaving::forget(meta)?; // so its window, if it's open, ends too
        report.stays(format!("{}, listed there for good", listed(meta)));
    }
    for meta in left_earlier {
        report.stays(format!(
            "perhaps {}, which left but couldn't be taken off there",
            listed(&meta)
        ));
    }
    Ok(())
}

/// What's said where something couldn't be removed.
fn again() -> &'static str {
    "Run `openherd uninstall` again: it goes on from here."
}

/// A path, as the person would write it.
fn shown(file: &Path) -> String {
    tilde(file)
}

/// "a", "a and b", "a, b and c".
fn and<T: AsRef<str>>(names: &[T]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Where the installer links programs to: `~/.local/bin`.
fn bin() -> PathBuf {
    home().join(".local").join("bin")
}

/// The person's home folder. A test has one of its own: none reaches the person's.
fn home() -> PathBuf {
    #[cfg(test)]
    assert!(
        crate::paths::has_test_home(),
        "a test here has a home of its own"
    );
    crate::paths::home()
}

/// OpenHerd's folder, as it's set; a test's own in a test, as [`home`].
fn base() -> PathBuf {
    #[cfg(test)]
    assert!(
        crate::paths::has_test_home(),
        "a test here has a home of its own"
    );
    crate::paths::base()
}
