//! The box's image: its files (`runner/agent/`, built into this binary), this program for Linux
//! (the box's helpers and the gate), the hash that says which files a box was built from, and
//! building it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::fail::stop;
use crate::paths::path;
use crate::run::{BOX, IMAGE, Out, last_chars, sh, sh_input, sh_lines};
use crate::{smol, ui};

use super::disk::OURS;
use super::parts::Parts;
use super::{BOX_BIN, apps};

/// The box's files, as `runner/agent/` holds them, by name.
pub(super) const FILES: [(&str, &str); 6] = [
    (
        "Dockerfile",
        include_str!("../../../../runner/agent/Dockerfile"),
    ),
    (
        "entrypoint.sh",
        include_str!("../../../../runner/agent/entrypoint.sh"),
    ),
    (
        "grok-managed.toml",
        include_str!("../../../../runner/agent/grok-managed.toml"),
    ),
    (
        "install-apps.sh",
        include_str!("../../../../runner/agent/install-apps.sh"),
    ),
    (
        "opencode.json",
        include_str!("../../../../runner/agent/opencode.json"),
    ),
    (
        "tmux.conf",
        include_str!("../../../../runner/agent/tmux.conf"),
    ),
];

/// The name of this program for Linux, next to this one, where the installers put it.
const BOX_BINARY: &str = "openherd-box";
/// The disk building the box takes, in GB, with one app and with all: its image and what the build
/// keeps (6.0 and 9.3 measured).
const BUILD_GB: &str = "6 to 9";

/// The image's label that holds the hash of the files it was built from.
const HASH_LABEL: &str = r#"{{ index .Config.Labels "openherd.hash" }}"#;
/// The image's label that says which update it's from: when that was built. Other builds keep it.
const UPDATE_LABEL: &str = r#"{{ index .Config.Labels "openherd.update" }}"#;

#[cfg(test)]
thread_local! {
    static TEST_BINARY: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with `binary` as the box's program, on this thread only. For tests.
#[cfg(test)]
pub(crate) fn with_box_binary<T>(binary: &Path, f: impl FnOnce() -> T) -> T {
    TEST_BINARY.with(|b| *b.borrow_mut() = Some(binary.to_path_buf()));
    let out = f();
    TEST_BINARY.with(|b| *b.borrow_mut() = None);
    out
}

/// This program for Linux, as the box runs it (the same CPU as Docker's): `OPENHERD_BOX_BINARY`,
/// or `openherd-box` next to this program, or on Linux this program itself.
pub(crate) fn box_binary() -> anyhow::Result<PathBuf> {
    #[cfg(test)]
    if let Some(binary) = TEST_BINARY.with(|b| b.borrow().clone()) {
        return Ok(binary);
    }
    if let Some(binary) = std::env::var_os("OPENHERD_BOX_BINARY") {
        let binary = PathBuf::from(binary);
        return if binary.is_file() {
            Ok(binary)
        } else {
            Err(stop!(
                "OPENHERD_BOX_BINARY names {}, which isn't there. Unset it, or install \
                 openherd again: {}",
                binary.display(),
                INSTALL
            ))
        };
    }
    // The installer's folder, or next to this program (through any link to it).
    let me = std::env::current_exe()?;
    let me = me.canonicalize().unwrap_or(me);
    let places = [
        crate::paths::base().join("runner").join(BOX_BINARY),
        me.with_file_name(BOX_BINARY),
    ];
    if let Some(found) = places.into_iter().find(|p| p.is_file()) {
        return Ok(found);
    }
    if cfg!(target_os = "linux") {
        return Ok(me);
    }
    Err(stop!(
        "The box's own program ({BOX_BINARY}) isn't next to openherd. Install openherd \
         again: {INSTALL}"
    ))
}

/// How to install openherd again, here.
pub(crate) const INSTALL: &str = if cfg!(windows) {
    "irm https://openherd.ai/run.ps1 | iex"
} else {
    "curl -fsSL https://openherd.ai/run.sh | sh"
};

/// The hash of the box's files and its program (`binary`, if there is one): the first 16 hex
/// characters of their SHA-256, with each file's lines ending in LF.
pub(crate) fn hash_of(binary: Option<&[u8]>) -> String {
    let mut h = Sha256::new();
    for (name, text) in FILES {
        h.update(name.as_bytes());
        h.update(text.replace("\r\n", "\n").as_bytes());
    }
    if let Some(bytes) = binary {
        h.update(bytes);
    }
    let mut hex = String::with_capacity(16);
    for byte in h.finalize().iter().take(8) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// The hash of the box's files: a box built from others is out of date.
pub(crate) fn agent_hash() -> String {
    let bytes = box_binary().ok().and_then(|b| std::fs::read(b).ok());
    hash_of(bytes.as_deref())
}

/// The hash of the files the box's image was built from, if it's built.
pub(super) fn image_hash() -> Option<String> {
    if smol::on() {
        return smol::built().map(|b| b.hash);
    }
    labelled(&["docker", "image", "inspect", "-f", HASH_LABEL, IMAGE])
}

/// The hash of the files the running box was built from, if it runs: it may be older than the
/// image.
pub(crate) fn box_hash() -> Option<String> {
    if smol::on() {
        return smol::made_from().map(|b| b.hash);
    }
    labelled(&["docker", "inspect", "-f", HASH_LABEL, BOX])
}

/// Whether the running box was built from other files than this OpenHerd's.
pub(crate) fn outdated() -> bool {
    box_hash().is_some_and(|built| built != agent_hash())
}

/// Whether the box's image was built from this OpenHerd's files.
pub(crate) fn built_from_these() -> bool {
    image_hash().is_some_and(|built| built == agent_hash())
}

/// Since when (seconds since 1970) the box's image has been newer than the box that runs: an
/// update built it, or newer files, and it goes in when the box starts again. None when the box
/// runs such an image, or doesn't run. One built only for another app isn't newer: the box that
/// runs got the app itself (`apps::put_in`).
pub(crate) fn waiting_since() -> Option<f64> {
    if smol::on() {
        let (image, running) = (smol::built()?, smol::made_from()?);
        let same = image.hash == running.hash && image.update == running.update;
        return (!same).then_some(image.created);
    }
    let from = format!("{HASH_LABEL} {UPDATE_LABEL}");
    let running = labelled(&["docker", "inspect", "-f", &from, BOX])?;
    let from = format!("{{{{.Created}}}} {from}");
    let image = labelled(&["docker", "image", "inspect", "-f", &from, IMAGE])?;
    let (created, image) = image.split_once(' ')?;
    // A time Docker wrote that can't be read counts from now: never past a deadline.
    (image != running).then(|| crate::listen::parse_when(created).unwrap_or_else(crate::paths::now))
}

/// What a label says, if Docker has what it's on.
pub(super) fn labelled(args: &[&str]) -> Option<String> {
    let out = sh(args);
    out.ok().then(|| out.stdout.trim().to_string())
}

/// Builds the box's image with the apps the agents here run, and `app`, at their newest, unless
/// it's built from these files and has them (or `fresh`: an update). Whether it built one. One
/// program at a time: another meanwhile finds the apps this one put in.
pub(crate) fn build(app: Option<&str>, fresh: bool) -> anyhow::Result<bool> {
    let _one = crate::lock::wait("image.lock", || {
        ui::say("Another window is putting the box together. This one goes on once it's done.");
    })?;
    let binary = box_binary()?;
    let bytes = std::fs::read(&binary).map_err(|e| {
        stop!(
            "Couldn't read {}: {e}. Install openherd again: {INSTALL}",
            binary.display()
        )
    })?;
    let want = hash_of(Some(&bytes));
    let built = image_hash();
    let has = apps::built();
    let wanted = apps::ids(&apps::wanted(app, fresh));
    let same_files = built.as_deref() == Some(want.as_str());
    if !fresh && same_files && wanted == apps::ids(&has) {
        return Ok(false);
    }
    let new = app.filter(|id| has.iter().all(|c| c.id != *id));
    ui::say(&building(built.is_some(), new));
    let dir = path(&["box"]);
    write_context(&dir, &bytes)?;
    let of = smol::Built {
        hash: want,
        apps: wanted,
        update: update(fresh),
        ..smol::Built::default()
    };
    let mut parts = Parts::default();
    let out = build_it(&dir, of, |line| parts.heard(line))?;
    if out.ok() {
        parts.done();
    }
    drop(parts);
    // Docker has what it built from: its copy of this program needn't stay here.
    let _ = std::fs::remove_dir_all(&dir);
    if !out.ok() {
        // Out of disk is the one failure the person fixes in Docker's settings.
        let full = if out.stderr.contains("no space left on device") {
            format!(
                "\nIt's out of disk: building the box takes {BUILD_GB} GB. {}",
                super::room::how_to_give_more()
            )
        } else {
            String::new()
        };
        return Err(stop!(
            "Building the box failed:\n{}{full}",
            why_failed(&out.stderr)
        ));
    }
    Ok(true)
}

/// Why a build failed, from what it wrote: the last lines of the step that did, which stand
/// between two rules under the step's own, long line. Without those, its last words.
pub(super) fn why_failed(wrote: &str) -> String {
    let step = wrote.rsplit("\n------\n").nth(1);
    let lines = step
        .filter(|s| s.starts_with(" > "))
        .and_then(|s| s.split_once('\n'));
    last_chars(lines.map_or(wrote, |(_, lines)| lines), 1500)
}

/// What the person is told as a build starts: that it's the first, if there's none (`built`), or
/// which app it's for (`new`, its id).
pub(super) fn building(built: bool, new: Option<&str>) -> String {
    let app = new.and_then(crate::agents::cli).map(|c| c.name);
    match (built, app) {
        (false, _) => {
            "Building the box, where your agents work. The first time takes a few minutes.".into()
        }
        (true, Some(app)) => {
            format!(
                "First, {app} goes into the box your agents work in. This takes about a minute."
            )
        }
        (true, None) => {
            "Building the box again, with the newest of what's in it. This takes a minute or two."
                .into()
        }
    }
}

/// What `docker build` is told: the apps the image gets (`wanted`), and the labels that say what
/// it's built from (`hash`) and has.
fn build_args(of: &smol::Built) -> Vec<String> {
    vec![
        format!("--build-arg=FRESH={}", seconds()),
        format!("--build-arg=APPS={}", of.apps),
        format!("--label=openherd.hash={}", of.hash),
        format!("--label=openherd.apps={}", of.apps),
        format!("--label=openherd.update={}", of.update),
        format!("--label={OURS}"),
        format!("--tag={IMAGE}"),
    ]
}

/// The time now, in whole seconds.
fn seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The update an image built now is from: this one when it's `fresh`, else the image's before it.
fn update(fresh: bool) -> String {
    if fresh {
        return seconds().to_string();
    }
    let before = if smol::on() {
        smol::built().map(|b| b.update)
    } else {
        labelled(&["docker", "image", "inspect", "-f", UPDATE_LABEL, IMAGE])
    };
    before.unwrap_or_default()
}

/// Builds the image from the files in `dir`, `each` hearing every line the builder writes.
fn build_it(dir: &Path, of: smol::Built, each: impl FnMut(&str)) -> anyhow::Result<Out> {
    let mut args = build_args(&of);
    if smol::on() {
        return smol::build(dir, &args, of, each);
    }
    args.push(dir.to_string_lossy().into_owned());
    let mut command = vec!["docker", "build"];
    command.extend(args.iter().map(String::as_str));
    Ok(sh_lines(&command, each))
}

/// Writes what Docker builds the box from to `dir`: the box's files, and its program as
/// `openherd`.
fn write_context(dir: &Path, binary: &[u8]) -> anyhow::Result<()> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    for (name, text) in FILES {
        std::fs::write(dir.join(name), text.replace("\r\n", "\n"))?;
    }
    let program = dir.join("openherd");
    std::fs::write(&program, binary)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Puts this runner's box program in the running box, which was built before it: the agent's
/// terminal runs it (`box session`). It goes in as root (through its input, as text), so the
/// agent can run it but not change it.
pub(super) fn put_session() -> anyhow::Result<()> {
    use base64::Engine;
    let binary = box_binary()?;
    let bytes = std::fs::read(&binary)?;
    let text = base64::engine::general_purpose::STANDARD.encode(bytes);
    let script = format!(
        r#"base64 -d > "{BOX_BIN}.new" && chmod 0755 "{BOX_BIN}.new" && mv "{BOX_BIN}.new" "{BOX_BIN}""#
    );
    let args = [
        "docker", "exec", "-u", "root", "-i", BOX, "sh", "-c", &script,
    ];
    let out = sh_input(&args, Some(&text));
    if out.ok() {
        return Ok(());
    }
    Err(stop!(
        "failed: docker exec -u root -i…\n{}",
        last_chars(&out.stderr, 800)
    ))
}

/// Puts this runner's box program in the running box when the box was built before it, so the
/// helpers the runner calls there (`openherd box …`) are this runner's.
pub(crate) fn current_helpers() -> anyhow::Result<()> {
    if box_hash() != Some(agent_hash()) {
        put_session()?;
    }
    Ok(())
}
