//! The gate and the agents' box on smolvm, each a machine of its own. The box has no network
//! card: its one way out is a socket to the gate. The gate's machine holds nothing but this
//! program. It reaches the internet, never this Mac or its network, and sees of this Mac only the
//! gate's own folders.

use std::path::{Path, PathBuf};

use crate::fail::stop;
use crate::paths::path;
use crate::run::{BOX, GATE, last_chars, sh, sh_input};
use crate::sandbox::{BOX_BIN, box_binary, box_env};

use super::image;
use super::limits;
use super::machine::{Folder, Machine, remove, running};
use super::room::{forget, tidy_sign_ins};

/// Where the gate listens in its machine, and the box finds it in its own.
const IN_GATE: &str = "/run/gate/gate.sock";
/// The gate's socket in the box.
pub(super) const IN_BOX: &str = "/run/gate.sock";
/// How big the agents' disk may grow, in bytes: 100 GB, as Colima's. The file takes what's in it.
const DISK: u64 = 100 * 1024 * 1024 * 1024;
/// What makes the box ready once its machine runs.
const PREPARE: &str = include_str!("prepare.sh");

/// A file or folder of smolvm's part of the state folder.
fn at(name: &str) -> PathBuf {
    path(&["smolvm", name])
}

/// The gate's socket on this Mac. Its folder is this user's only.
fn socket() -> PathBuf {
    at("gate-socket").join("gate.sock")
}

/// The disk with the agents' home and their folders.
pub(super) fn disk() -> PathBuf {
    at("agents.img")
}

/// Says that the disk holds the agents' files: made once it's formatted.
fn disk_used() -> PathBuf {
    at("agents.img.used")
}

/// Says that the files were taken off the disk without smolvm, which may have missed some.
fn disk_rescued() -> PathBuf {
    at("agents.img.rescued")
}

/// Such a disk, once another takes its place.
pub(super) fn old_disk() -> PathBuf {
    at("agents-rescued.img")
}

/// Has the disk kept when another takes its place.
pub(super) fn keep_disk() -> std::io::Result<()> {
    std::fs::write(disk_rescued(), "")
}

/// The gate's machine.
fn gate() -> Machine {
    let see = |here, inside, writes| Folder {
        here,
        inside,
        writes,
    };
    let runs = [
        BOX_BIN,
        "gate",
        "--listen",
        "unix:/run/gate/gate.sock",
        "--dir",
        "/gate",
        "--secrets",
        "/secrets",
        "--policy",
        "/rules/policy.json",
        "--keep",
    ];
    Machine {
        name: GATE.into(),
        cpus: 2,
        memory_mib: 1024,
        disk_gib: 4,
        image: at("gate-root").display().to_string(),
        folders: vec![
            see(path(&["ca"]), "/gate/ca", true),
            see(path(&["log"]), "/gate/log", true),
            see(path(&["keys"]), "/gate/keys", true),
            see(path(&["secrets"]), "/secrets", false),
            see(at("rules"), "/rules", false),
        ],
        serves: Some((IN_GATE, socket())),
        internet: true,
        runs: runs.map(String::from).to_vec(),
        ..Machine::default()
    }
}

/// The agents' box.
fn agents_box() -> Machine {
    let size = limits::size();
    Machine {
        name: BOX.into(),
        cpus: size.cpus,
        memory_mib: size.memory_mib,
        disk_gib: 60,
        image: image::file().display().to_string(),
        disk: Some(disk()),
        reaches: Some((socket(), IN_BOX)),
        env: box_env(),
        runs: [BOX_BIN, "box", "way-out"].map(String::from).to_vec(),
        ..Machine::default()
    }
}

/// Makes and starts the machine of a sign-in, called `name`: from the box's image, with the
/// internet, none of the person's files, and the folder `out` as its `~/out`.
pub(crate) fn start_sign_in(name: &str, out: Option<&Path>) -> anyhow::Result<()> {
    tidy_sign_ins();
    #[cfg(all(unix, not(test)))]
    end_with_this(name)?;
    let out = out.map(|out| Folder {
        here: out.to_path_buf(),
        inside: "/home/agent/out",
        writes: true,
    });
    Machine {
        name: name.into(),
        cpus: 2,
        memory_mib: 2048,
        disk_gib: 20,
        image: image::file().display().to_string(),
        folders: out.into_iter().collect(),
        internet: true,
        env: vec![("LANG", "C.UTF-8".into())],
        // Long enough for every sign-in, which ends by itself before.
        runs: ["sleep", "3600"].map(String::from).to_vec(),
        ..Machine::default()
    }
    .start()
}

/// Takes the machine of a sign-in away when this program is stopped meanwhile: by a Ctrl-C, say.
/// Docker does as much for a container.
#[cfg(all(unix, not(test)))]
fn end_with_this(name: &str) -> std::io::Result<()> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let mut stops = signal_hook::iterator::Signals::new([SIGHUP, SIGINT, SIGTERM])?;
    let name = name.to_string();
    std::thread::spawn(move || {
        for stop in stops.forever() {
            remove_sign_in(&name);
            let _ = signal_hook::low_level::emulate_default_handler(stop);
        }
    });
    Ok(())
}

/// Takes the machine of a sign-in away, with all it kept.
pub(crate) fn remove_sign_in(name: &str) {
    if remove(name).is_ok() {
        forget(name);
    }
}

/// Starts the gate, and then the box from its image.
pub(crate) fn start() -> anyhow::Result<()> {
    start_gate()?;
    start_box()
}

/// Starts the gate again if its machine was cut off and the box's goes on: the box finds the new
/// one where the other was. Docker does this by itself. None if there was nothing to do. The
/// caller holds the sandbox ([`crate::sandbox::hold`]).
pub(crate) fn mend() -> Option<anyhow::Result<()>> {
    let cut_off = super::on() && !running(GATE) && running(BOX);
    cut_off.then(start_gate)
}

/// Starts the gate, and keeps its certificate for the box (`state/gate.pem`).
pub(crate) fn start_gate() -> anyhow::Result<()> {
    remove(GATE)?;
    make_gate_root()?;
    let socket = socket();
    if let Some(dir) = socket.parent() {
        private(dir)?;
    }
    let _ = std::fs::remove_file(&socket);
    gate().start()?;
    let ca = path(&["ca", crate::sandbox::GATE_CA]);
    super::wait_until("The gate", || {
        let made = std::fs::read_to_string(&ca).unwrap_or_default();
        made.contains("END CERTIFICATE") && socket.exists()
    })
    .map_err(|e| match said(GATE).as_str() {
        "" => e,
        words => stop!("The gate didn't start: {words}"),
    })?;
    std::fs::copy(&ca, path(&["gate.pem"]))?;
    Ok(())
}

/// The gate's machine's files: this program for Linux, and no other. And its rules: the same file
/// as `state/policy.json`, in a folder, since a machine sees folders only.
fn make_gate_root() -> anyhow::Result<()> {
    let root = at("gate-root");
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["etc", "tmp", "usr/local/bin"] {
        std::fs::create_dir_all(root.join(dir))?;
    }
    std::fs::write(root.join("etc/passwd"), "root:x:0:0:root:/:/none\n")?;
    let program = root.join(BOX_BIN.trim_start_matches('/'));
    std::fs::copy(box_binary()?, &program)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    }
    let rules = at("rules");
    std::fs::create_dir_all(&rules)?;
    let rules = rules.join("policy.json");
    let _ = std::fs::remove_file(&rules);
    std::fs::hard_link(path(&["policy.json"]), &rules)?;
    Ok(())
}

/// Makes `dir` this user's only.
fn private(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Starts the box: a new machine from the image, with the agents' disk.
fn start_box() -> anyhow::Result<()> {
    ready(&agents_box())?;
    // What the running box was made from: the image may be newer later.
    std::fs::copy(image::note(), at("box.json"))?;
    Ok(())
}

/// Starts the box with no gate, and so no way out, to move the agents' files: no agent runs in it.
pub(super) fn start_still() -> anyhow::Result<()> {
    ready(&Machine {
        reaches: None,
        ..agents_box()
    })
}

/// Starts `machine`, the box, and makes it ready for agents.
fn ready(machine: &Machine) -> anyhow::Result<()> {
    remove(BOX)?;
    let held = || sh(&["/usr/sbin/lsof", "-t", &disk().to_string_lossy()]);
    super::wait_until("The box before this one still runs: a new one", || {
        held().stdout.trim().is_empty()
    })?;
    // smolvm keeps the image unpacked: that of an image before this one goes.
    let unpacked = super::program::data(BOX).join("image.json");
    let same = |of: &Path| std::fs::read(of).ok();
    if same(&unpacked) != same(&image::note()) {
        forget(BOX);
        std::fs::create_dir_all(super::program::data(BOX))?;
        std::fs::copy(image::note(), &unpacked)?;
    }
    let new = !has_files();
    if new {
        std::fs::File::create(disk())?.set_len(DISK)?;
    }
    machine.start()?;
    let pem = std::fs::read_to_string(path(&["gate.pem"])).unwrap_or_default();
    let first = if new { "new" } else { "" };
    let out = sh_input(
        &[
            "smolvm", BOX, "exec", "-i", "-u", "root", "--", "sh", "-c", PREPARE, "sh", first,
        ],
        Some(&pem),
    );
    if !out.ok() {
        return Err(stop!(
            "The box started, but couldn't be made ready: {}",
            last_chars(&format!("{}\n{}", out.stdout, out.stderr), 600)
        ));
    }
    std::fs::File::create(disk_used())?;
    Ok(())
}

/// Whether the agents' disk is there and holds their files.
pub(super) fn has_files() -> bool {
    disk_used().exists() && disk().exists()
}

/// The room that [`new_disk`] makes, in bytes.
pub(super) fn goes() -> u64 {
    let goes = if disk_rescued().exists() {
        old_disk()
    } else {
        disk()
    };
    super::room::bytes(&goes).unwrap_or(0)
}

/// Takes the agents' disk away: the next start makes an empty one.
pub(super) fn new_disk() -> anyhow::Result<()> {
    remove(BOX)?;
    if disk_rescued().exists() && disk().exists() {
        std::fs::rename(disk(), old_disk())?;
    }
    for file in [disk_used(), disk_rescued(), disk()] {
        if file.exists() {
            std::fs::remove_file(file)?;
        }
    }
    Ok(())
}

/// Copies the agents' disk to a folder of its own, which it gives: on a Mac's disk a copy takes
/// no time and no room.
pub(super) fn copy_of_disk() -> anyhow::Result<PathBuf> {
    let dir = at("copy");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    std::fs::copy(disk(), dir.join("agents.img"))?;
    Ok(dir)
}

/// What the box that's there was made from.
pub(crate) fn made_from() -> Option<image::Built> {
    let text = std::fs::read_to_string(at("box.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Stops the box and the gate, and takes their machines away: the agents' disk stays.
pub(crate) fn down() {
    // One that doesn't stop is found when the next starts.
    let _ = remove(BOX);
    let _ = remove(GATE);
    let _ = std::fs::remove_file(at("box.json"));
}

/// The last thing the program of the machine `name` wrote.
pub(crate) fn said(name: &str) -> String {
    let logs = sh(&["smolvm", name, "logs"]);
    let last = logs.stdout.lines().chain(logs.stderr.lines()).last();
    last.unwrap_or_default().trim().to_string()
}
