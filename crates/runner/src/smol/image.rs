//! The box's image without Docker: from the same Dockerfile, by `BuildKit`, the builder that Docker
//! itself builds with, in a machine of its own that goes on from its last build. What it builds
//! is a file here, which the box's machine is made from.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fail::said;
use crate::paths::{now, path};
use crate::run::{IMAGE, Out, sh, sh_lines};

use super::limits;
use super::machine::{Folder, Machine, stop};
use super::program::BUILDER;

/// `BuildKit`'s own image, this version.
const BUILDKIT: &str = "docker.io/moby/buildkit:v0.35.2@sha256:806a47f64ca083ba5729962932a9a5221cce2caf09948e20e671161835091f0c";
/// What the builder keeps of earlier builds, in MB: the steps of the newest, and some before it.
const KEEPS_MB: &str = "8000";

/// What the box's image was built from, and when: noted beside it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Built {
    /// The hash of its files.
    pub(crate) hash: String,
    /// The agents' apps in it, by id.
    pub(crate) apps: String,
    /// The update it's from: when that was built. Other builds keep it.
    pub(crate) update: String,
    /// When it was built.
    #[serde(default)]
    pub(crate) created: f64,
}

/// Where the image is, and what's noted of it.
pub(super) fn folder() -> PathBuf {
    path(&["smolvm", "image"])
}

/// What's noted of it.
pub(super) fn note() -> PathBuf {
    folder().join("built.json")
}

/// The image's file, if it's built.
pub(super) fn file() -> PathBuf {
    folder().join("agent.tar")
}

/// What the image was built from: None when there's none.
pub(crate) fn built() -> Option<Built> {
    let text = std::fs::read_to_string(note()).ok()?;
    file().is_file().then_some(())?;
    serde_json::from_str(&text).ok()
}

/// The machine that builds: its files are the box's (`context`), and what it built goes beside
/// the one before.
fn builder(context: PathBuf) -> Machine {
    let size = limits::builder();
    let see = |here, inside, writes| Folder {
        here,
        inside,
        writes,
    };
    let runs = [
        "buildkitd",
        "--root",
        "/workspace/buildkit",
        "--oci-worker-snapshotter=overlayfs",
    ];
    Machine {
        name: BUILDER.into(),
        cpus: size.cpus,
        memory_mib: size.memory_mib,
        disk_gib: 60,
        image: BUILDKIT.into(),
        folders: vec![see(context, "/context", false), see(folder(), "/out", true)],
        internet: true,
        runs: runs.map(String::from).to_vec(),
        ..Machine::default()
    }
}

/// The program that talks to the builder in its machine, with `args`.
fn buildctl<'a>(args: &[&'a str]) -> Vec<&'a str> {
    [
        &["smolvm", BUILDER, "exec", "--stream", "--", "buildctl"],
        args,
    ]
    .concat()
}

/// What `docker build`'s `--build-arg=K=V` and `--label=K=V` are to `BuildKit`'s own command.
pub(super) fn option(arg: &str) -> Option<String> {
    let (flag, value) = arg.strip_prefix("--")?.split_once('=')?;
    matches!(flag, "build-arg" | "label").then(|| format!("--opt={flag}:{value}"))
}

/// Builds the image from the files in `context`, as `docker build` would with `args`, and gives
/// `each` every line the builder writes.
pub(crate) fn build(
    context: &Path,
    args: &[String],
    of: Built,
    each: impl FnMut(&str),
) -> anyhow::Result<Out> {
    let out = run(context, args, each);
    stop(BUILDER);
    let out = out?;
    if !out.ok() {
        return Ok(out);
    }
    let of = Built {
        created: now(),
        ..of
    };
    let new = folder().join("new.tar");
    // The builder leaves it open to everyone on this Mac.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(new, file())?;
    std::fs::write(note(), serde_json::to_string(&of)?)?;
    Ok(out)
}

/// Starts the builder and builds: what the build did.
fn run(context: &Path, args: &[String], each: impl FnMut(&str)) -> anyhow::Result<Out> {
    std::fs::create_dir_all(folder())?;
    let ready = builder(context.to_path_buf()).start_again();
    ready
        .and_then(|()| answers())
        .map_err(|why| anyhow::Error::new(super::Broken(said(&why))))?;
    let options: Vec<String> = args.iter().filter_map(|a| option(a)).collect();
    let output = format!("--output=type=docker,name={IMAGE},dest=/out/new.tar");
    let mut build = buildctl(&[
        "build",
        "--progress=plain",
        "--frontend=dockerfile.v0",
        "--local=context=/context",
        "--local=dockerfile=/context",
        &output,
    ]);
    build.extend(options.iter().map(String::as_str));
    let out = sh_lines(&build, each);
    if out.ok() {
        sh(&buildctl(&["prune", "--keep-storage", KEEPS_MB]));
    }
    Ok(out)
}

/// Waits for the builder, which takes a moment to start.
fn answers() -> anyhow::Result<()> {
    super::wait_until("The builder", || sh(&buildctl(&["debug", "workers"])).ok())
}
