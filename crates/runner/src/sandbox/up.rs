//! Starting and stopping the gate and the box. The box's network has no route out but the gate.
//! The gate reaches the internet on a network of its own, not Docker's default one, so no other
//! container can use it (and the keys it adds). The gate runs from the box's image, as this
//! program (`openherd gate`).

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::agents::{Meta, agents};
use crate::fail::stop;
use crate::paths::{host_of, path};
use crate::run::{
    BOX, GATE, HOME_VOLUME, IMAGE, NET, OUT, WORK, WORK_VOLUME, in_box, put, sh, sh_checked,
};
use crate::{signin, ui};

use super::disk::OURS;
use super::env::box_env;
use super::gpu::Cards;
use super::image::{agent_hash, box_hash, build, put_session};
use super::limits::{CAPS, GATE_MEMORY, Size, resize, size};
use super::policy::tell_gate;
use super::{BOX_BIN, apps, prune, running};

/// The box's network's option that gives its bridge no address on the computer that runs Docker:
/// with one, the box could reach that computer's own services there.
pub(super) const NO_HOST_ADDRESS: &str = "com.docker.network.bridge.inhibit_ipv4=true";
/// Where the gate puts its certificate, which the box trusts, in its folder `ca/`.
pub(super) const GATE_CA: &str = "gate-ca.pem";

/// Starts the gate and the box from scratch, for every project here (and `new`).
pub(crate) fn up(new: Option<&Meta>, fresh: bool) -> anyhow::Result<()> {
    for dir in ["ca", "log", "agents"] {
        std::fs::create_dir_all(path(&[dir]))?;
    }
    private_dirs()?;
    let pol = tell_gate(new)?;
    let built = build(new.map(|m| m.agent.as_str()), fresh)?;
    let step = ui::step("Starting the gate and the box");
    down(true);
    start_gate()?;
    start_box()?;
    put(
        ".gitconfig",
        "[user]\n\tname = OpenHerd agent\n\temail = agent@openherd.invalid\n",
    )?;
    put_sign_ins()?;
    let site = pol["sites"]
        .get(0)
        .and_then(Value::as_str)
        .unwrap_or("openherd.ai");
    wait_for_gate(site)?;
    step.done_as("The gate and the box are running");
    super::setup::rerun(); // what agents installed beyond their folders, in this new box
    if built {
        prune(); // the box before this one is gone: what its build left can go
    }
    crate::leaving::tidy(new.map(|m| m.name.as_str()));
    Ok(())
}

/// The folders only the gate reads (the person's sign-ins, the agents' keys): this user's only.
fn private_dirs() -> anyhow::Result<()> {
    for dir in ["secrets", "keys"] {
        let dir = path(&[dir]);
        std::fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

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

fn start_box() -> anyhow::Result<()> {
    // Made here, for their label; a volume that's there already stays as it is.
    for volume in [HOME_VOLUME, WORK_VOLUME] {
        sh_checked(&["docker", "volume", "create", "--label", OURS, volume])?;
    }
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

/// Waits for the box to reach `site` through the gate, which takes a moment to open its port
/// after it writes its certificate.
fn wait_for_gate(site: &str) -> anyhow::Result<()> {
    let host = host_of(site);
    let health = format!("https://{host}/health");
    for _ in 0..60 {
        let code = in_box(
            &[
                "curl",
                "-s",
                "-m",
                "5",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                &health,
            ],
            None,
        );
        if code.stdout == "200" {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Err(stop!(
        "The box can't reach {host} through the gate: check your internet, then `docker logs \
         openherd-gate`."
    ))
}

/// The CLIs' sign-ins as the box holds them: shaped like the real ones, with placeholders in
/// place of every key (the gate adds the real ones).
fn put_sign_ins() -> anyhow::Result<()> {
    for (rel, text) in signin::box_sign_ins()? {
        put(&rel, &text)?;
    }
    Ok(())
}

/// Whether the running box stays: it does when it's up, and built from these files or (when
/// it's older) another agent runs in it, since building a new one stops every terminal.
pub(super) fn keeps_box(up: bool, outdated: bool, others: impl FnOnce() -> bool) -> bool {
    up && (!outdated || others())
}

/// Makes sure the box and the gate run, and that the gate knows this agent's project. Every
/// project shares the one box: a new one only changes the gate's rules. A running box gets its
/// share of the computer as it is now (`docker update`), with nothing in it restarting. A box
/// built from older files is rebuilt only while no other agent runs in it: rebuilding stops every
/// terminal, so while others run, it stays, and `openherd update` rebuilds it when the person
/// chooses. One program at a time: another that starts an agent meanwhile finds the box running.
pub(crate) fn ensure_up(meta: &Meta) -> anyhow::Result<()> {
    let _one = crate::lock::wait("up.lock", || {
        ui::say("Another window is getting the sandbox ready. This one goes on once it is.");
    })?;
    let outdated = box_hash() != Some(agent_hash());
    let up_now = running(GATE) && running(BOX);
    if keeps_box(up_now, outdated, || others_running(meta)) {
        keep_up(meta, outdated)?;
    } else {
        up(Some(meta), false)?;
    }
    apps::put_in(meta)
}

/// Tells the running box and the gate of the agent's project, with nothing in them restarting.
fn keep_up(meta: &Meta, outdated: bool) -> anyhow::Result<()> {
    if outdated {
        ui::say(
            "This openherd comes with a newer box. Your other agents are running in this one, so \
             it stays: `openherd update` builds the new one, and restarts them in their \
             conversations.",
        );
    }
    if let Err(e) = resize(size()) {
        ui::say(&format!(
            "The box keeps its earlier share of this computer: {e}"
        ));
    }
    tell_gate(Some(meta))?; // fresh sign-ins too; the gate reads them on each request
    put_sign_ins()?;
    if outdated {
        put_session()?; // this runner's, which is newer than the box
    }
    crate::leaving::tidy(Some(&meta.name));
    Ok(())
}

/// Whether an agent other than this one has its terminal running in the box.
fn others_running(meta: &Meta) -> bool {
    agents()
        .iter()
        .any(|m| m.name != meta.name && crate::listen::look(&m.name).0.is_some())
}

/// Stops the box and the gate. Agents' folders and conversations are kept.
pub(crate) fn down(quiet: bool) {
    for container in [BOX, GATE] {
        sh(&["docker", "rm", "-f", container]);
    }
    sh(&["docker", "network", "rm", NET, OUT]);
    if !quiet {
        ui::say(
            "The box and the gate are stopped. Your agents' folders and conversations are kept: \
             `openherd open` picks up where they were.",
        );
    }
}

/// Rebuilds the box with the newest agent CLIs, and removes what the build before left. Agents
/// come back as they were ([`restart`]).
pub(crate) fn update() -> anyhow::Result<()> {
    let was_up = running(BOX);
    build(None, true)?;
    let mut versions = String::new();
    if was_up {
        restart(&crate::listen::before_restart())?;
        versions = apps::versions();
    }
    prune();
    let versions = versions.trim_end();
    ui::say(&if apps::wanted(None, true).is_empty() {
        "The box has no agent apps now: each is added when its agent joins.".to_string()
    } else if versions.is_empty() {
        "The box has the newest agent CLIs.".to_string()
    } else {
        format!("The box has the newest agent CLIs:\n{versions}")
    });
    Ok(())
}

/// Starts the box again, from its image, under its agents as `before` found them: each terminal
/// that ran, in its conversation, and each listener that ran, as this program; one the restart cut
/// off hears so, and carries on. Each comes back even when the box didn't start: the first
/// failure.
pub(crate) fn restart(before: &crate::listen::Before) -> anyhow::Result<()> {
    let started = up(None, false);
    let back = crate::listen::after_restart(before);
    started.and(back)
}
