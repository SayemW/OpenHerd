//! What OpenHerd has in Docker: its two containers, two networks, two volumes and the box's
//! images, in the Docker the runner itself uses. Each is looked for by its exact name (images by
//! OpenHerd's label), taken only if something only OpenHerd sets says it's OpenHerd's, and only
//! if no other container uses it. It's removed by its ID, or its exact name where Docker has no
//! ID for it; never with a prune, a pattern or `-f` on anything but OpenHerd's own containers.

use serde_json::Value;

use super::{Report, and};
use crate::fail::stop;
use crate::run::{
    BOX, GATE, HOME_VOLUME, IMAGE, NET, OUT, Out, WORK_VOLUME, last_chars, sh, sh_checked,
};
use crate::sandbox::{LABEL, docker_problem};
use crate::ui;

/// A kind of thing in Docker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Container,
    Network,
    Volume,
    Image,
}

impl Kind {
    /// Docker's word for it, in its commands too.
    fn word(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Network => "network",
            Self::Volume => "volume",
            Self::Image => "image",
        }
    }
}

/// A thing of OpenHerd's in Docker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Thing {
    kind: Kind,
    /// What Docker removes it by: its ID, a volume's name, or the box's image's tag.
    id: String,
    /// What it's called; an older build of the box's image has no name.
    name: Option<&'static str>,
}

/// What was found in Docker.
#[derive(Debug, Default)]
pub(super) struct Found {
    /// What's OpenHerd's, in the order it's removed.
    pub(super) ours: Vec<Thing>,
    /// What stays, and why: what may not be OpenHerd's, and what something else uses.
    pub(super) stays: Vec<String>,
}

/// Looks for OpenHerd's things in Docker. Stops if Docker doesn't answer. OpenHerd's own Docker on
/// Windows isn't looked in: it goes whole (`wsl`).
pub(super) fn find() -> anyhow::Result<Found> {
    if crate::engine::ours() {
        return Ok(Found::default());
    }
    if let Some(problem) = docker_problem() {
        return Err(stop!("{problem}"));
    }
    let mut found = Found::default();
    let boxes = containers(&mut found)?;
    networks(&mut found, &boxes)?;
    volumes(&mut found, &boxes)?;
    images(&mut found)?;
    Ok(found)
}

impl Found {
    /// What was found, in words, onto `report`.
    pub(super) fn tell(&self, report: &mut Report) {
        for kind in [Kind::Container, Kind::Network, Kind::Volume, Kind::Image] {
            let of_kind = || self.ours.iter().filter(move |t| t.kind == kind);
            let names: Vec<&str> = of_kind().filter_map(|t| t.name).collect();
            if !names.is_empty() {
                let s = if names.len() > 1 { "s" } else { "" };
                let with = if kind == Kind::Volume {
                    ": every agent's folder and conversations, with any work that isn't pushed"
                } else {
                    ""
                };
                report.goes(format!("the {}{s} {}{with}", kind.word(), and(&names)));
            }
            let older = of_kind().filter(|t| t.name.is_none()).count();
            if older > 0 {
                let s = if older > 1 { "s" } else { "" };
                report.goes(format!("{older} older image{s} of the box"));
            }
        }
        for stays in &self.stays {
            report.stays(stays.clone());
        }
    }

    fn take(&mut self, kind: Kind, id: &str, name: Option<&'static str>) {
        self.ours.push(Thing {
            kind,
            id: id.to_string(),
            name,
        });
    }

    /// Takes `name`, a network or a volume, if it's `proven` to be OpenHerd's and no container
    /// but OpenHerd's uses it.
    fn take_if(
        &mut self,
        kind: Kind,
        id: &str,
        name: &'static str,
        proven: bool,
    ) -> anyhow::Result<()> {
        let word = kind.word();
        if !proven {
            self.stays.push(format!(
                "the {word} {name}, as nothing shows that OpenHerd made it. If it's not yours: \
                 docker {word} rm {name}"
            ));
            return Ok(());
        }
        // A container that never started is on a network by its name only.
        let users = self.users(word, &[id, name])?;
        if users.is_empty() {
            self.take(kind, id, Some(name));
        } else {
            self.stays
                .push(format!("the {word} {name}, used by {}", and(&users)));
        }
        Ok(())
    }

    /// The containers, running or not, that use a thing by its ID or name, but OpenHerd's own.
    fn users(&self, filter: &str, called: &[&str]) -> anyhow::Result<Vec<String>> {
        let filters: Vec<String> = called.iter().map(|c| format!("{filter}={c}")).collect();
        let mut args = vec!["container", "ls", "-a"];
        for filter in &filters {
            args.extend(["--filter", filter]); // Docker lists what matches any of them
        }
        let all = listed(&args, "{{.Names}}")?;
        Ok(all
            .into_iter()
            .filter(|(id, _)| !self.ours.iter().any(|t| t.id == *id))
            .map(|(_, name)| name)
            .collect())
    }
}

/// OpenHerd's two containers: the one of each name that has OpenHerd's label, which it gets from
/// the box's image. Each as Docker describes it.
fn containers(found: &mut Found) -> anyhow::Result<Vec<Value>> {
    let mut boxes = Vec::new();
    for (id, names) in listed(&["container", "ls", "-a"], "{{.Names}}")? {
        let Some(name) = [BOX, GATE]
            .into_iter()
            .find(|name| names.split(',').any(|n| n == *name))
        else {
            continue;
        };
        let Some(about) = inspected(Kind::Container, &id)? else {
            continue;
        };
        if has_label(&about["Config"]["Labels"]) {
            found.take(Kind::Container, &id, Some(name));
            boxes.push(about);
        } else {
            found.stays.push(format!(
                "the container {name}, which isn't OpenHerd's: it has no label {LABEL}"
            ));
        }
    }
    Ok(boxes)
}

/// OpenHerd's two networks: the one of each name that has OpenHerd's label, or that its own
/// containers (`boxes`) are on.
fn networks(found: &mut Found, boxes: &[Value]) -> anyhow::Result<()> {
    for (id, named) in listed(&["network", "ls"], "{{.Name}}")? {
        let Some(name) = [NET, OUT].into_iter().find(|name| *name == named) else {
            continue;
        };
        let Some(about) = inspected(Kind::Network, &id)? else {
            continue;
        };
        let proven = has_label(&about["Labels"])
            || boxes
                .iter()
                .any(|b| b["NetworkSettings"]["Networks"][name]["NetworkID"] == id.as_str());
        found.take_if(Kind::Network, &id, name, proven)?;
    }
    Ok(())
}

/// OpenHerd's two volumes: the one of each name that has OpenHerd's label, or that its own
/// containers (`boxes`) keep their files in.
fn volumes(found: &mut Found, boxes: &[Value]) -> anyhow::Result<()> {
    let all = docker(&["volume", "ls", "--format", "{{.Name}}"])?;
    for name in [HOME_VOLUME, WORK_VOLUME] {
        if !all.lines().any(|line| line.trim() == name) {
            continue;
        }
        let Some(about) = inspected(Kind::Volume, name)? else {
            continue;
        };
        let mounts = |b: &Value| b["Mounts"].as_array().cloned().unwrap_or_default();
        let proven = has_label(&about["Labels"])
            || boxes
                .iter()
                .flat_map(mounts)
                .any(|m| m["Type"] == "volume" && m["Name"] == name);
        found.take_if(Kind::Volume, name, name, proven)?;
    }
    Ok(())
}

/// The box's images: those with OpenHerd's label, under the box's tag or (older builds) none. One
/// with another tag is the person's own, made from the box's.
fn images(found: &mut Found) -> anyhow::Result<()> {
    let ls = ["image", "ls", "--no-trunc", "--quiet"];
    let label = format!("label={LABEL}");
    let labelled = docker(&[&ls[..], &["--filter", &label]].concat())?;
    let mut ids: Vec<&str> = labelled.split_whitespace().collect();
    ids.sort_unstable();
    ids.dedup();
    for id in &ids {
        let Some(about) = inspected(Kind::Image, id)? else {
            continue;
        };
        let tags: Vec<&str> = about["RepoTags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        image(found, id, &tags)?;
    }
    let tagged = docker(&[&ls[..], &[IMAGE]].concat())?;
    if tagged.split_whitespace().any(|id| !ids.contains(&id)) {
        found.stays.push(format!(
            "the image {IMAGE}, which isn't OpenHerd's: it has no label {LABEL}"
        ));
    }
    Ok(())
}

/// One image with OpenHerd's label: taken under the box's tag, or by its ID if it has no tag.
fn image(found: &mut Found, id: &str, tags: &[&str]) -> anyhow::Result<()> {
    let others: Vec<&str> = tags.iter().copied().filter(|t| *t != IMAGE).collect();
    if !others.is_empty() {
        found.stays.push(format!(
            "the image {}, made from the box's under a name of its own",
            and(&others)
        ));
    }
    if !tags.is_empty() && !tags.contains(&IMAGE) {
        return Ok(());
    }
    let (name, what) = if tags.is_empty() {
        (None, "an older image of the box".to_string())
    } else {
        (Some(IMAGE), format!("the image {IMAGE}"))
    };
    let users = found.users("ancestor", &[id])?;
    if users.is_empty() {
        found.take(Kind::Image, name.unwrap_or(id), name);
    } else {
        found.stays.push(format!("{what}, used by {}", and(&users)));
    }
    Ok(())
}

/// Removes OpenHerd's things from Docker, as they're found now. What can't be removed stops it,
/// with the rest of OpenHerd still here; with `force`, it stays and `report` names it.
pub(super) fn remove(force: bool, report: &mut Report) -> anyhow::Result<()> {
    let mut found = match find() {
        Ok(found) => found,
        Err(_) if force => {
            report.stays(unreached());
            return Ok(());
        }
        Err(why) => return Err(why),
    };
    let step = (!found.ours.is_empty()).then(|| ui::step("Removing the box from Docker"));
    let mut failed = Vec::new();
    found.ours.retain(|thing| match drop_thing(thing) {
        Ok(()) => true,
        Err(why) => {
            failed.push(why);
            false
        }
    });
    if !failed.is_empty() && !force {
        return Err(stop!(
            "Docker couldn't remove:\n  {}\nOpenHerd's own files are still here. Run `openherd \
             uninstall` again, or `openherd uninstall --force` to leave that in Docker.",
            failed.join("\n  ")
        ));
    }
    if let Some(step) = step.filter(|_| failed.is_empty()) {
        step.done_as("The box is gone from Docker");
    }
    found.stays.extend(failed);
    found.tell(report);
    Ok(())
}

/// Removes one thing: why it couldn't be, or nothing once it's gone, whoever removed it.
fn drop_thing(thing: &Thing) -> Result<(), String> {
    let word = thing.kind.word();
    let out = if thing.kind == Kind::Container {
        run(&[word, "rm", "-f", &thing.id])
    } else {
        run(&[word, "rm", &thing.id])
    };
    if out.ok() || missing(&out) {
        return Ok(());
    }
    let name = thing.name.unwrap_or(&thing.id);
    Err(format!(
        "the {word} {name}: {}",
        last_chars(&out.stderr, 300)
    ))
}

/// What's said of OpenHerd's things in a Docker that doesn't answer.
pub(super) fn unreached() -> String {
    format!(
        "in Docker, which didn't answer: OpenHerd's containers, networks, volumes and image, with \
         the agents' folders and conversations. Once Docker runs, these remove them: docker rm -f \
         {BOX} {GATE}; docker network rm {NET} {OUT}; docker volume rm {HOME_VOLUME} \
         {WORK_VOLUME}; docker image rm {IMAGE}"
    )
}

/// Whether labels, as Docker describes them, hold OpenHerd's.
fn has_label(labels: &Value) -> bool {
    labels.get(LABEL).is_some()
}

/// Things Docker lists, each with its whole ID and its `name`, as Docker's template for it.
fn listed(args: &[&str], name: &str) -> anyhow::Result<Vec<(String, String)>> {
    let format = format!("{{{{.ID}}}} {name}");
    let out = docker(&[args, &["--no-trunc", "--format", &format]].concat())?;
    Ok(out
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .map(|(id, name)| (id.to_string(), name.to_string()))
        .collect())
}

/// A thing as Docker describes it; None if it's gone since it was listed.
fn inspected(kind: Kind, id: &str) -> anyhow::Result<Option<Value>> {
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
fn missing(out: &Out) -> bool {
    let said = out.stderr.to_lowercase();
    out.code > 0 && (said.contains("no such") || said.contains("not found"))
}

/// The containers that aren't OpenHerd's in the Docker that the command `docker` reaches; none when
/// it doesn't answer.
pub(super) fn others(docker: &[&str]) -> Vec<String> {
    let ls = ["container", "ls", "-a", "--format", "{{.Names}}"];
    let out = sh(&[docker, &ls[..]].concat());
    let names = out.stdout.lines().filter(|_| out.ok()).map(str::trim);
    names
        .filter(|name| ![BOX, GATE, ""].contains(name))
        .map(str::to_string)
        .collect()
}

/// Runs Docker's command, the one the runner uses.
fn run(args: &[&str]) -> Out {
    sh(&[&["docker"], args].concat())
}

/// Runs Docker's command, which must succeed: what it wrote.
fn docker(args: &[&str]) -> anyhow::Result<String> {
    sh_checked(&[&["docker"], args].concat())
}
