//! The agents' apps in the box: those that agents on this computer run, so nobody downloads the
//! others. The image is built with them, and its label says which it has. An agent whose app isn't
//! in the running box gets it installed there, with nothing restarting; the next image has it.

use crate::agents::{CLIS, Cli, Meta, agents, cli};
use crate::fail::stop;
use crate::run::{BOX, IMAGE, in_box, last_chars, sh};
use crate::ui;

use super::image::labelled;

/// The image's label that names its apps, by their ids.
const APPS_LABEL: &str = r#"{{ index .Config.Labels "openherd.apps" }}"#;

/// Where the installer marks each app that's whole, by its id (`install-apps.sh`).
const MARKS: &str = "/opt/apps";

/// The command that tells whether the box has the app, run in the box.
pub(super) fn has(app: &Cli) -> [String; 3] {
    ["test".into(), "-e".into(), format!("{MARKS}/{}", app.id)]
}

/// The apps the box's image has.
pub(super) fn built() -> Vec<&'static Cli> {
    let label = if crate::smol::on() {
        crate::smol::built().map(|b| b.apps)
    } else {
        labelled(&["docker", "image", "inspect", "-f", APPS_LABEL, IMAGE])
    };
    let label = label.unwrap_or_default();
    CLIS.iter()
        .filter(|c| label.split(' ').any(|id| id == c.id))
        .collect()
}

/// The apps the next image gets: those the agents here run, and `new`. An update (`fresh`) leaves
/// the others out; any other build keeps what the image has.
pub(super) fn wanted(new: Option<&str>, fresh: bool) -> Vec<&'static Cli> {
    let kept = if fresh { Vec::new() } else { built() };
    let here = agents();
    CLIS.iter()
        .filter(|c| {
            new == Some(c.id)
                || here.iter().any(|m| m.agent == c.id)
                || kept.iter().any(|k| k.id == c.id)
        })
        .collect()
}

/// The apps' ids, as `install-apps` and the image's label take them.
pub(super) fn ids(apps: &[&Cli]) -> String {
    let ids: Vec<&str> = apps.iter().map(|c| c.id).collect();
    ids.join(" ")
}

/// The versions of the apps the box was built with, one to a line.
pub(super) fn versions() -> String {
    let apps = built();
    // Each answers on a line of its own, if with nothing.
    let ask = |c: &&Cli| format!("echo \"$({} --version | head -1)\"", c.program);
    let ask: Vec<String> = apps.iter().map(ask).collect();
    let said = in_box(&["sh", "-c", &ask.join("; ")], None).stdout;
    let line = |(app, said): (&&Cli, &str)| Some(format!("  {} {}", app.name, number(said)?));
    let lines: Vec<String> = apps.iter().zip(said.lines()).filter_map(line).collect();
    lines.join("\n")
}

/// The version in what an app says of itself: `codex-cli 0.178.0`, `2.1.34 (Claude Code)`.
pub(super) fn number(said: &str) -> Option<&str> {
    said.split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
}

/// Makes sure the running box has the agent's app.
pub(super) fn put_in(meta: &Meta) -> anyhow::Result<()> {
    let Some(app) = cli(&meta.agent) else {
        return Ok(());
    };
    if in_box(&has(app).each_ref().map(String::as_str), None).ok() {
        return Ok(());
    }
    let step = ui::step(&format!("Adding {} to the box", app.name));
    let out = sh(&["docker", "exec", "-u", "root", BOX, "install-apps", app.id]);
    if !out.ok() {
        return Err(stop!(
            "Couldn't add {} to the box. Check your internet, then run the same command again.\n{}",
            app.name,
            last_chars(&out.stderr, 800)
        ));
    }
    step.done_as(&format!("{} is in the box", app.name));
    Ok(())
}
