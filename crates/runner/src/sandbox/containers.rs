//! The gate and the box as Docker's containers. The box's network has no route out but the gate.
//! The gate reaches the internet on a network of its own, not Docker's default one, so no other
//! container can use it (and the keys it adds). The gate runs from the box's image, as this
//! program (`openherd gate`).

use std::path::Path;
use std::time::Duration;

use crate::fail::stop;
use crate::paths::path;
use crate::run::{BOX, GATE, HOME_VOLUME, IMAGE, NET, OUT, WORK, WORK_VOLUME, sh, sh_checked};
use crate::ui;

use super::BOX_BIN;
use super::disk::OURS;
use super::env::box_env;
use super::gpu::Cards;
use super::limits::{CAPS, GATE_MEMORY, Size, size};
use super::up::GATE_CA;

/// The box's network's option that gives its bridge no address on the computer that runs Docker:
/// with one, the box could reach that computer's own services there.
pub(super) const NO_HOST_ADDRESS: &str = "com.docker.network.bridge.inhibit_ipv4=true";
/// A folder or file here, as a mount at `inside` in a container.
fn mount(host: &Path, inside: &str) -> String {
    format!("{}:{inside}", host.display())
}

/// How Docker runs the gate: as the owner of the state folder (on Linux and macOS), with its
/// folder, its rules and the person's sign-ins. Its memory is capped; a gate that runs out is
/// killed and starts again (five times at most), while `docker stop` stops it for good.
// Only Linux and macOS ask who owns the state folder, which may fail.
#[cfg_attr(not(unix), allow(clippy::unnecessary_wraps))]
pub(super) fn gate_command() -> anyhow::Result<Vec<String>> {
    let mut args: Vec<String> = [
        "docker",
        "run",
        "-d",
        "--name",
        GATE,
        "--network",
        OUT,
        "--entrypoint",
        BOX_BIN,
        "--memory",
        GATE_MEMORY,
        "--restart",
        "on-failure:5",
    ]
    .map(String::from)
    .to_vec();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let owner = std::fs::metadata(crate::paths::state())?;
        args.extend(["--user".into(), format!("{}:{}", owner.uid(), owner.gid())]);
    }
    let mounts = [
        mount(&path(&["ca"]), "/gate/ca"),
        mount(&path(&["policy.json"]), "/gate/policy.json:ro"),
        mount(&path(&["log"]), "/gate/log"),
        mount(&path(&["secrets"]), "/secrets:ro"),
        mount(&path(&["keys"]), "/gate/keys"),
    ];
    for m in mounts {
        args.extend(["-v".into(), m]);
    }
    let gate = [
        IMAGE,
        "gate",
        "--listen",
        "0.0.0.0:8080",
        "--dir",
        "/gate",
        "--secrets",
        "/secrets",
    ];
    args.extend(gate.map(String::from));
    Ok(args)
}

/// Starts the gate, and gives the box its certificate (`state/gate.pem`) once the gate made it.
fn start_gate() -> anyhow::Result<()> {
    sh_checked(&[
        "docker",
        "network",
        "create",
        "--label",
        OURS,
        "--internal",
        "-o",
        NO_HOST_ADDRESS,
        NET,
    ])?;
    sh_checked(&["docker", "network", "create", "--label", OURS, OUT])?;
    let args = gate_command()?;
    sh_checked(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    sh_checked(&["docker", "network", "connect", NET, GATE]).map_err(why_not_started)?;
    let ca = path(&["ca", GATE_CA]);
    for _ in 0..120 {
        let made = std::fs::read_to_string(&ca).unwrap_or_default();
        if made.contains("END CERTIFICATE") {
            std::fs::copy(&ca, path(&["gate.pem"]))?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(why_not_started(stop!(
        "The gate didn't start: `docker logs openherd-gate` says why."
    )))
}

/// Why the gate didn't start: its own last words if it stopped, as Docker's `error` then says
/// only that it's gone; `error` if it still runs.
pub(super) fn why_not_started(error: anyhow::Error) -> anyhow::Error {
    let state = "{{.State.Status}} {{.RestartCount}}";
    let now = sh(&["docker", "inspect", "-f", state, GATE]);
    let logs = sh(&["docker", "logs", "--tail", "1", GATE]);
    let words = logs.stderr.trim();
    if now.stdout.trim() == "running 0" || words.is_empty() {
        return error;
    }
    // Docker makes a folder it can't see here in its own machine, where only root may write.
    if words.contains("Permission denied") {
        let folder = crate::paths::state();
        return stop!(
            "The gate didn't start: {words}\nDocker may not see {}. Share that folder in your \
             Docker app's settings, then run this again.",
            folder.display()
        );
    }
    stop!("The gate didn't start: {words}")
}

/// How Docker runs the box: the agents run as `agent`, and `sudo` makes them root inside, with
/// only [`CAPS`]; its share of the computer (`size`), and its graphics cards; and the volumes that
/// keep the agents' home and folders.
pub(super) fn box_command(size: Size, cards: &Cards) -> Vec<String> {
    let mut args: Vec<String> = [
        "docker",
        "run",
        "-d",
        "--init",
        "--name",
        BOX,
        "--network",
        NET,
        "--hostname",
        "openherd-box",
        "--cap-drop",
        "ALL",
    ]
    .map(String::from)
    .to_vec();
    for cap in CAPS {
        args.extend(["--cap-add".into(), cap.into()]);
    }
    args.extend(size.flags());
    // No crash dumps unless an agent asks (`ulimit -c unlimited`): they'd land in its repository,
    // with the terminal's settings in them.
    args.extend(["--ulimit".into(), "core=0:-1".into()]);
    // Shared memory as an ordinary Linux has it, half the memory: Docker's 64 MB is too little
    // for programs that pass their work through it, such as PyTorch's data loaders.
    args.extend(["--shm-size".into(), format!("{}m", size.memory_mib / 2)]);
    args.extend(cards.flags());
    let mounts = [
        mount(&path(&["gate.pem"]), "/gate-ca/gate.pem:ro"),
        format!("{HOME_VOLUME}:/home/agent"),
        format!("{WORK_VOLUME}:{WORK}"),
    ];
    for m in mounts {
        args.extend(["-v".into(), m]);
    }
    for (k, v) in box_env() {
        args.extend(["-e".into(), format!("{k}={v}")]);
    }
    args.push(IMAGE.into());
    args
}

/// Makes the volumes that keep the agents' home and folders, with OpenHerd's label: Docker itself
/// would make them without, and an uninstall would leave them. One that's there stays as it is.
pub(crate) fn make_volumes() -> anyhow::Result<()> {
    for volume in [HOME_VOLUME, WORK_VOLUME] {
        sh_checked(&["docker", "volume", "create", "--label", OURS, volume])?;
    }
    Ok(())
}

/// Starts the box, with the volumes that keep the agents' home and folders.
fn start_box() -> anyhow::Result<()> {
    make_volumes()?;
    let start = |cards: &Cards| {
        let args = box_command(size(), cards);
        sh_checked(&args.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let cards = Cards::here();
    let started = start(&cards);
    // A card is a help, never a reason for the box not to start.
    if let Err(why) = &started
        && !cards.none()
    {
        sh(&["docker", "rm", "-f", BOX]); // made, though it didn't start
        ui::say(&cards.unshared(&why.to_string()));
        start(&Cards::default())?;
        return Ok(());
    }
    started.map(drop)
}

/// Starts the gate, and then the box.
pub(super) fn start() -> anyhow::Result<()> {
    start_gate()?;
    start_box()
}

/// Takes the gate, the box and their networks away.
pub(super) fn down() {
    for container in [BOX, GATE] {
        sh(&["docker", "rm", "-f", container]);
    }
    sh(&["docker", "network", "rm", NET, OUT]);
}
