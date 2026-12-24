//! What `openherd uninstall` removes and what it leaves. Every test has a home folder of its own
//! and a stand-in for Docker (`Docker`), which keeps containers, networks, volumes and images as
//! Docker does: nothing here can reach the person's, even when a test fails (`with_home`,
//! `run::sh`).

mod colima;
mod docker;
mod flow;
mod folder;
#[cfg(unix)]
mod shell;
mod wsl;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::run::{Fake, Out, said};

/// A thing in the stand-in Docker: its kind, as Docker's commands name it, its ID, its names (an
/// image's tags), and what `inspect` says of it.
#[derive(Debug, Clone)]
struct Thing {
    kind: &'static str,
    id: String,
    names: Vec<String>,
    about: Value,
}

/// A stand-in for Docker.
#[derive(Debug, Default)]
struct Docker {
    things: Vec<Thing>,
    /// Whether it answers.
    down: bool,
    /// The IDs and names it won't remove.
    stuck: Vec<String>,
    /// Every program run, with its arguments.
    ran: Vec<Vec<String>>,
    /// What Colima says of its machines.
    machines: String,
    /// Where WSL has OpenHerd's Linux, as `uninstall::wsl` is told; `unknown`: Windows can't say.
    wsl: String,
}

/// It, shared with the stand-in for every program.
type Shared = Rc<RefCell<Docker>>;

/// OpenHerd's label.
fn label() -> Value {
    json!({"openherd.box": "1"})
}

/// A container from `image`, on `networks`, with `volumes`.
fn container(name: &str, image: &str, networks: &[&str], volumes: &[&str]) -> Thing {
    let nets: serde_json::Map<String, Value> = networks
        .iter()
        .map(|n| ((*n).to_string(), json!({"NetworkID": format!("id-{n}")})))
        .collect();
    let mounts: Vec<Value> = volumes
        .iter()
        .map(|v| json!({"Type": "volume", "Name": v}))
        .collect();
    let labels = if image == "id-openherd-agent:latest" {
        label()
    } else {
        json!({})
    };
    Thing {
        kind: "container",
        id: format!("id-{name}"),
        names: vec![name.into()],
        about: json!({"Image": image, "Config": {"Labels": labels}, "Mounts": mounts,
                      "NetworkSettings": {"Networks": nets}}),
    }
}

/// A network or a volume.
fn named(kind: &'static str, name: &str, labels: &Value) -> Thing {
    let id = if kind == "volume" {
        name.to_string()
    } else {
        format!("id-{name}")
    };
    Thing {
        kind,
        id,
        names: vec![name.into()],
        about: json!({"Labels": labels}),
    }
}

/// An image with these tags.
fn image(id: &str, tags: &[&str], labels: &Value) -> Thing {
    Thing {
        kind: "image",
        id: id.into(),
        names: tags.iter().map(ToString::to_string).collect(),
        about: json!({"RepoTags": tags, "Config": {"Labels": labels}}),
    }
}

/// All that OpenHerd has in Docker while the box runs.
fn openherds() -> Vec<Thing> {
    let image_id = "id-openherd-agent:latest";
    vec![
        container(
            "openherd-box",
            image_id,
            &["openherd-net"],
            &["openherd-home", "openherd-work"],
        ),
        container(
            "openherd-gate",
            image_id,
            &["openherd-net", "openherd-out"],
            &[],
        ),
        named("network", "openherd-net", &label()),
        named("network", "openherd-out", &label()),
        named("volume", "openherd-home", &label()),
        named("volume", "openherd-work", &label()),
        image(image_id, &["openherd-agent:latest"], &label()),
    ]
}

impl Docker {
    fn new(things: Vec<Thing>) -> Shared {
        Rc::new(RefCell::new(Self {
            things,
            ..Self::default()
        }))
    }

    /// The names of what's in it, by kind: "volume openherd-home".
    fn has(&self) -> Vec<String> {
        self.things
            .iter()
            .flat_map(|t| t.names.iter().map(|n| format!("{} {n}", t.kind)))
            .collect()
    }

    /// Whether a container matches `docker container ls`'s filter.
    fn uses(container: &Thing, filter: &str) -> bool {
        let about = &container.about;
        match filter.split_once('=') {
            Some(("network", id)) => about["NetworkSettings"]["Networks"]
                .as_object()
                .is_some_and(|nets| nets.iter().any(|(k, n)| k == id || n["NetworkID"] == id)),
            Some(("volume", name)) => about["Mounts"]
                .as_array()
                .is_some_and(|mounts| mounts.iter().any(|m| m["Name"] == name)),
            Some(("ancestor", id)) => about["Image"] == id,
            Some(("label", label)) => about["Config"]["Labels"].get(label).is_some(),
            _ => panic!("a filter Docker isn't asked: {filter}"),
        }
    }

    /// `docker KIND ls …`.
    fn ls(&self, kind: &str, rest: &[&str]) -> Out {
        let all = |flag: &str| {
            let flags = rest.windows(2).filter(|two| two[0] == flag);
            flags.map(|two| two[1]).collect::<Vec<_>>()
        };
        let filters = all("--filter");
        let tag = rest.last().filter(|_| kind == "image");
        let found = self.things.iter().filter(|t| {
            t.kind == kind
                && if filters.is_empty() {
                    tag.is_none_or(|tag| t.names.iter().any(|n| n == tag))
                } else {
                    filters.iter().any(|f| Self::uses(t, f))
                }
        });
        let lines = found.map(|t| match all("--format").first().copied() {
            Some("{{.Name}}" | "{{.Names}}") => t.names.join(","),
            Some(_) => format!("{} {}", t.id, t.names.join(",")),
            None => t.id.clone(),
        });
        said(&lines.collect::<Vec<_>>().join("\n"))
    }

    /// `docker KIND rm ID`.
    fn rm(&mut self, kind: &str, id: &str) -> Out {
        let is_it = |t: &Thing| t.kind == kind && (t.id == id || t.names.iter().any(|n| n == id));
        if self.stuck.iter().any(|s| s == id) {
            return failed("it won't");
        }
        let Some(at) = self.things.iter().position(is_it) else {
            return failed(&format!("Error: No such {kind}: {id}"));
        };
        let thing = &mut self.things[at];
        // An image with another tag loses only this one.
        thing.names.retain(|n| kind != "image" || n != id);
        if kind != "image" || thing.names.is_empty() {
            self.things.remove(at);
        }
        said("")
    }

    fn answer(&mut self, args: &[&str]) -> Out {
        self.ran
            .push(args.iter().map(ToString::to_string).collect());
        match args {
            ["docker", ..] if self.down => failed("Cannot connect to the Docker daemon"),
            [
                "docker",
                "--context",
                "colima",
                "container",
                "ls",
                rest @ ..,
            ]
            | ["docker", "container", "ls", rest @ ..] => self.ls("container", rest),
            ["docker", kind, "ls", rest @ ..] => self.ls(kind, rest),
            ["docker", kind, "inspect", id] => {
                let it = |t: &&Thing| t.kind == *kind && t.id == *id;
                self.things.iter().find(it).map_or_else(
                    || failed(&format!("Error: No such {kind}: {id}")),
                    |t| said(&json!([t.about]).to_string()),
                )
            }
            ["docker", kind, "rm", "-f", id] | ["docker", kind, "rm", id] => self.rm(kind, id),
            ["docker", "exec", ..] => failed("No such container"),
            ["env", _, _, "list", "--json"] => said(&self.machines),
            ["env", _, _, "delete", ..] => {
                self.machines.clear();
                said("")
            }
            ["powershell", .., script] if script.contains("Lxss") => match self.wsl.as_str() {
                "unknown" => failed("Access is denied"),
                at => said(at),
            },
            ["wsl.exe", "--unregister", name] if self.stuck.iter().any(|s| s == name) => {
                failed("it won't")
            }
            ["wsl.exe", "--unregister", _] => {
                self.wsl.clear();
                said("")
            }
            _ => said(""),
        }
    }

    /// Checks that nothing was forced but OpenHerd's own containers, and nothing of Docker's
    /// pruned. (Colima's own `prune` clears what it downloaded.)
    fn was_careful(&self) {
        for args in &self.ran {
            let docker = args[0] == "docker";
            assert!(!docker || !args.iter().any(|a| a == "prune"), "{args:?}");
            let forced = docker && args.iter().any(|a| a == "-f" || a == "--force");
            let own = [
                "id-openherd-box",
                "id-openherd-gate",
                "id-openherd-signin-47594",
            ];
            assert!(
                !forced || (args[1] == "container" && own.contains(&args[4].as_str())),
                "{args:?}"
            );
        }
    }
}

/// What a program that failed, saying `why`, did.
fn failed(why: &str) -> Out {
    Out {
        code: 1,
        stdout: String::new(),
        stderr: why.to_string(),
    }
}

/// The stand-in, for `with_fake`.
fn fake(docker: &Shared) -> Fake {
    let docker = Rc::clone(docker);
    Box::new(move |args, _| docker.borrow_mut().answer(args))
}

/// Writes a file, with the folders it's in.
fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// OpenHerd as its installer leaves it in `base`.
fn install(base: &Path) {
    let program = if cfg!(windows) {
        "openherd.exe"
    } else {
        "openherd"
    };
    write(&base.join("runner").join(program), "program");
    write(&base.join("runner").join("openherd-box"), "program");
    write(
        &base.join("runner").join("source"),
        "https://openherd.ai/run\n",
    );
    write(&base.join("state").join("log").join("update.log"), "log");
}
