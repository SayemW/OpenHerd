//! Asking Docker, as `docker` does: what it lists, how it describes a thing, and whether there's
//! no such thing.

use serde_json::Value;

use super::docker::Kind;
use crate::fail::stop;
use crate::run::{Out, last_chars, sh, sh_checked};

/// Things Docker lists, each with its whole ID and its `name`, as Docker's template for it.
pub(super) fn listed(args: &[&str], name: &str) -> anyhow::Result<Vec<(String, String)>> {
    let format = format!("{{{{.ID}}}} {name}");
    let out = docker(&[args, &["--no-trunc", "--format", &format]].concat())?;
    Ok(out
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .map(|(id, name)| (id.to_string(), name.to_string()))
        .collect())
}

/// A thing as Docker describes it; None if it's gone since it was listed.
pub(super) fn inspected(kind: Kind, id: &str) -> anyhow::Result<Option<Value>> {
    let word = kind.word();
    let out = run(&[word, "inspect", id]);
    if !out.ok() && missing(&out) {
        return Ok(None);
    }
    let about: Option<Value> = serde_json::from_str(&out.stdout).ok();
    match about {
        Some(mut about) if out.ok() && about[0].is_object() => Ok(Some(about[0].take())),
        _ => Err(stop!(
            "Docker couldn't say what the {word} {id} is. Run `openherd uninstall` again.\n{}",
            last_chars(&out.stderr, 300)
        )),
    }
}

/// Whether Docker said there's no such thing (not that there's no Docker: its command started).
pub(super) fn missing(out: &Out) -> bool {
    let said = out.stderr.to_lowercase();
    out.code > 0 && (said.contains("no such") || said.contains("not found"))
}

/// Runs Docker's command, the one the runner uses.
pub(super) fn run(args: &[&str]) -> Out {
    sh(&[&["docker"], args].concat())
}

/// Runs Docker's command, which must succeed: what it wrote.
pub(super) fn docker(args: &[&str]) -> anyhow::Result<String> {
    sh_checked(&[&["docker"], args].concat())
}
