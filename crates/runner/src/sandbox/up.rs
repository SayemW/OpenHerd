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
    BOX, COPILOT_DUMMY, DUMMY, GATE, HOME_VOLUME, IMAGE, NET, OUT, WORK, WORK_VOLUME, in_box, put,
    sh, sh_checked,
};
use crate::{signin, ui};

use super::image::{agent_hash, box_hash, build, put_session};
use super::limits::{CAPS, GATE_MEMORY, Size, resize, size};
use super::{BOX_BIN, launch, prune, running, write_policy};

/// The box's network's option that gives its bridge no address on the computer that runs Docker:
/// with one, the box could reach that computer's own services there.
pub(super) const NO_HOST_ADDRESS: &str = "com.docker.network.bridge.inhibit_ipv4=true";
/// Where the gate puts its certificate, which the box trusts, in its folder `ca/`.
pub(super) const GATE_CA: &str = "gate-ca.pem";
/// The box's own addresses, which programs in it reach directly: its apps, not this computer.
const LOCAL: &str = "localhost,127.0.0.1,::1";
/// The agents' CLIs' versions, after an update.
const VERSIONS: &str = "claude --version; codex --version; agy --version; grok --version; \
                        copilot --version | head -1; opencode --version";

/// Starts the gate and the box from scratch, for every project here (and `new`).
pub(crate) fn up(new: Option<&Meta>, fresh: bool) -> anyhow::Result<()> {
    for dir in ["ca", "log", "agents"] {
        std::fs::create_dir_all(path(&[dir]))?;
    }
    private_dirs()?;
    let pol = write_policy(new)?;
    signin::save_keys(new)?;
    let built = build(fresh)?;
    ui::say("Starting the gate and the box…");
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
        "--internal",
        "-o",
        NO_HOST_ADDRESS,
        NET,
    ])?;
    sh_checked(&["docker", "network", "create", OUT])?;
    let args = gate_command()?;
    sh_checked(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    sh_checked(&["docker", "network", "connect", NET, GATE])?;
    let ca = path(&["ca", GATE_CA]);
    for _ in 0..120 {
        let made = std::fs::read_to_string(&ca).unwrap_or_default();
        if made.contains("END CERTIFICATE") {
            std::fs::copy(&ca, path(&["gate.pem"]))?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(stop!(
        "The gate didn't start: `docker logs openherd-gate` says why."
    ))
}

/// What the box's programs see: the gate as their proxy (but for the box's own `localhost`), its
/// certificate trusted, placeholders for every key, and no updates of their own.
fn box_env() -> Vec<(&'static str, String)> {
    let proxy = format!("http://{GATE}:8080");
    let certs = "/etc/ssl/certs/ca-certificates.crt";
    let mut env: Vec<(&'static str, String)> = vec![("HOME", "/home/agent".into())];
    for k in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
        env.push((k, proxy.clone()));
    }
    let fixed = [
        ("NO_PROXY", LOCAL),
        ("no_proxy", LOCAL),
        ("NODE_EXTRA_CA_CERTS", certs),
        // Node's own fetch and https go straight out, where there's no route, unless told the
        // proxy is there; that warns it's experimental, in every Node program, so it doesn't.
        ("NODE_USE_ENV_PROXY", "1"),
        ("NODE_OPTIONS", "--disable-warning=UNDICI-EHPA"),
        ("CODEX_CA_CERTIFICATE", certs),
        ("SSL_CERT_FILE", certs),
        ("GH_TOKEN", DUMMY),
        ("CLAUDE_CODE_OAUTH_TOKEN", DUMMY),
        ("COPILOT_GITHUB_TOKEN", COPILOT_DUMMY),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("DISABLE_AUTOUPDATER", "1"),
        ("AGY_CLI_DISABLE_AUTO_UPDATE", "true"),
        ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1"),
        ("COPILOT_AUTO_UPDATE", "false"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("OPENCODE_CONFIG", "/etc/opencode/opencode.json"),
        ("LANG", "C.UTF-8"),
        ("LC_ALL", "C.UTF-8"),
        ("COLORTERM", "truecolor"),
    ];
    env.extend(fixed.map(|(k, v)| (k, v.to_string())));
    env
}

/// How Docker runs the box: the agents run as `agent`, and `sudo` makes them root inside, with
/// only [`CAPS`]; its share of the computer (`size`); and the volumes that keep the agents' home
/// and folders.
pub(super) fn box_command(size: Size) -> Vec<String> {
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
    let args = box_command(size());
    sh_checked(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(())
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
/// chooses.
pub(crate) fn ensure_up(meta: &Meta) -> anyhow::Result<()> {
    let outdated = box_hash() != Some(agent_hash());
    let up_now = running(GATE) && running(BOX);
    if !keeps_box(up_now, outdated, || others_running(meta)) {
        return up(Some(meta), false);
    }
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
    write_policy(Some(meta))?;
    signin::save_keys(Some(meta))?; // fresh sign-ins; the gate reads them on each request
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

/// Starts the box and the gate again, and every agent's terminal in it.
pub(crate) fn restart() -> anyhow::Result<()> {
    up(None, false)?;
    for meta in agents() {
        launch(&meta, None)?;
    }
    Ok(())
}

/// Rebuilds the box with the newest agent CLIs, restarting agents in their conversations, and
/// removes what the build before left.
pub(crate) fn update() -> anyhow::Result<()> {
    let was_up = running(BOX);
    build(true)?;
    let mut versions = String::new();
    if was_up {
        restart()?;
        versions = in_box(&["sh", "-c", VERSIONS], None).stdout;
    }
    prune();
    let versions = versions.trim_end();
    ui::say(&if versions.is_empty() {
        "The box has the newest agent CLIs.".to_string()
    } else {
        format!("The box has the newest agent CLIs:\n{versions}")
    });
    Ok(())
}
