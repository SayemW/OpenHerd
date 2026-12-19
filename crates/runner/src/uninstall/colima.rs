//! The Docker that OpenHerd's installer sets up on a Mac without one: Colima. Everything in it
//! goes with it, other programs' things too, so it's only removed when the person says so for it
//! alone, and only when the installer left its note ([`MADE`]) that it made Colima's machine.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Report, again, and, bin, folder::Folder, links, shown};
use crate::fail::stop;
use crate::run::{BOX, GATE, Out, last_chars, sh};
use crate::ui;

/// The installer's note, beside Colima's programs, that it made Colima's machine here.
const MADE: &str = "made-by-openherd";
/// Colima's name for its one machine, unless it's told another.
const MACHINE: &str = "default";
/// The programs the installer links into `~/.local/bin`.
const PROGRAMS: [&str; 4] = ["colima", "lima", "limactl", "docker"];
/// Docker's builder, which it links among Docker's plugins.
const BUILDER: &str = "docker-buildx";

/// What goes with it, in words.
pub(super) const ALL: &str = "Docker (Colima), with everything in it, and its programs";

/// The Colima in OpenHerd's folder.
#[derive(Debug)]
pub(super) enum Colima {
    /// There's none.
    None,
    /// The installer set it up, its machine too.
    Ours {
        /// Where its programs are, in OpenHerd's folder.
        dir: PathBuf,
        /// Whether its machine is there still.
        machine: bool,
        /// The containers in it that aren't OpenHerd's, if it's running.
        others: Vec<String>,
    },
    /// Its programs are in OpenHerd's folder, but it isn't surely only OpenHerd's: why.
    Unsure(String),
}

/// Looks for the Colima that OpenHerd's installer set up in its folder.
pub(super) fn find(folder: Option<&Folder>) -> Colima {
    // With neither, it's at most a download that broke off: it goes with the folder.
    let there = |d: &PathBuf| d.join(MADE).is_file() || d.join("bin").join("colima").is_file();
    let Some(dir) = folder.map(|f| f.at("docker")).filter(there) else {
        return Colima::None;
    };
    if !dir.join(MADE).is_file() {
        return Colima::Unsure("OpenHerd's installer didn't make its machine".into());
    }
    let list = colima(&dir, &["list", "--json"]);
    if !list.ok() {
        return Colima::Unsure("it couldn't say what machines it has".into());
    }
    let machines: Vec<String> = list
        .stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|m| m["name"].as_str().map(str::to_string))
        .collect();
    let more: Vec<&str> = machines
        .iter()
        .map(String::as_str)
        .filter(|m| *m != MACHINE)
        .collect();
    if !more.is_empty() {
        return Colima::Unsure(format!("it has other machines: {}", and(&more)));
    }
    Colima::Ours {
        machine: !machines.is_empty(),
        others: others(),
        dir,
    }
}

/// The containers in Colima's Docker that aren't OpenHerd's; none when it isn't running.
fn others() -> Vec<String> {
    let ls = ["container", "ls", "-a", "--format", "{{.Names}}"];
    let out = sh(&[&["docker", "--context", "colima"], &ls[..]].concat());
    if !out.ok() {
        return Vec::new();
    }
    out.stdout
        .lines()
        .map(str::trim)
        .filter(|name| ![BOX, GATE, ""].contains(name))
        .map(str::to_string)
        .collect()
}

impl Colima {
    /// Whether there's one in OpenHerd's folder.
    pub(super) fn there(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// The question it takes, when it's OpenHerd's to remove.
    pub(super) fn question(&self) -> Option<String> {
        let Self::Ours { others, .. } = self else {
            return None;
        };
        let too = if others.is_empty() {
            String::new()
        } else {
            format!(" ({})", and(others))
        };
        Some(format!(
            "OpenHerd also set up Docker on this Mac (Colima). Remove it too? Everything in it \
             goes, other programs' containers{too}, images and volumes too."
        ))
    }

    /// What's said of it when it stays.
    pub(super) fn tell(&self, report: &mut Report) {
        match self {
            Self::None => {}
            Self::Ours { dir, .. } => report.stays(format!(
                "Docker (Colima), which OpenHerd set up, with everything else in it, and its \
                 programs in {}. To remove it later, install OpenHerd again and run `openherd \
                 uninstall --colima`",
                shown(dir)
            )),
            Self::Unsure(why) => report.stays(format!(
                "Colima, with its programs in OpenHerd's folder, as {why}"
            )),
        }
    }

    /// Removes it: its machine, with everything in it, the installer's links to its programs,
    /// and the programs.
    pub(super) fn remove(&self, folder: &Folder, report: &mut Report) -> anyhow::Result<()> {
        let Self::Ours { dir, machine, .. } = self else {
            return Ok(());
        };
        let step = ui::step("Removing Docker (Colima)");
        if *machine {
            let out = colima(dir, &["delete", "--profile", MACHINE, "--data", "--force"]);
            if !out.ok() {
                return Err(stop!(
                    "Colima couldn't be removed. {}\n{}",
                    again(),
                    last_chars(&out.stderr, 800)
                ));
            }
        }
        // What it downloaded (its Linux, some 330 MB), which any Colima downloads again.
        colima(dir, &["prune", "--force"]);
        let mut made = PROGRAMS.map(|p| (bin().join(p), p)).to_vec();
        made.push((links::docker_plugins().join(BUILDER), BUILDER));
        for (link, program) in made {
            if linked(&link, program, dir) {
                links::remove(&link)?;
            }
        }
        folder.remove("docker")?;
        step.done_as("Docker (Colima) is removed");
        report.goes(ALL.into());
        report.stays(
            "Colima's settings (~/.colima), if they're there: other programs may use them".into(),
        );
        Ok(())
    }
}

/// Whether `link` is the installer's, to `program` of Colima's in `dir`.
pub(super) fn linked(link: &Path, program: &str, dir: &Path) -> bool {
    links::to(link, &dir.join("bin").join(program))
}

/// Runs the Colima in `dir`, which finds its Lima beside it.
fn colima(dir: &Path, args: &[&str]) -> Out {
    let path = crate::sandbox::starter_path()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let path = format!("PATH={path}");
    let program = dir
        .join("bin")
        .join("colima")
        .to_string_lossy()
        .into_owned();
    sh(&[&["env", &path, &program], args].concat())
}
