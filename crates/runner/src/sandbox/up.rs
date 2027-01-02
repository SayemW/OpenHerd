//! Starting and stopping the gate and the box, which are Docker's containers
//! ([`super::containers`]) or machines of smolvm's ([`crate::smol`]).

use std::time::Duration;

use serde_json::Value;

use crate::agents::{Meta, agents};
use crate::fail::stop;
use crate::paths::{host_of, path};
use crate::run::{BOX, GATE, in_box, put};
use crate::{signin, smol, ui};

use super::image::{agent_hash, box_hash, build, put_session};
use super::limits::{resize, size};
use super::policy::tell_gate;
use super::{apps, containers, prune, running};

/// Where the gate puts its certificate, which the box trusts, in its folder `ca/`.
pub(crate) const GATE_CA: &str = "gate-ca.pem";

/// Holds the sandbox, for as long as it's kept: one program at a time starts it, moves it or
/// starts it again. Another that wants to meanwhile waits, and finds it as this one left it.
/// Whoever holds off updates too does that first.
pub(crate) fn hold() -> std::io::Result<std::fs::File> {
    crate::lock::wait("up.lock", || {
        ui::say("Another window is getting the sandbox ready. This one goes on once it is.");
    })
}

/// Starts the gate and the box from scratch, for every project here (and `new`), for a caller
/// that holds the sandbox ([`hold`]). When smolvm doesn't work here, it goes back to Docker.
pub(crate) fn up(new: Option<&Meta>, fresh: bool) -> anyhow::Result<()> {
    match up_here(new, fresh) {
        Err(why) if smol::broken(&why) => {
            smol::fall_back(&why)?;
            start(new, false)
        }
        done => done,
    }
}

/// Starts them as [`up`] does, and only on what the sandbox runs on now. A machine of smolvm's
/// that was cut off may start the second time.
pub(crate) fn up_here(new: Option<&Meta>, fresh: bool) -> anyhow::Result<()> {
    match start(new, fresh) {
        Err(why) if smol::broken(&why) => {
            start(new, false).map_err(|again| if smol::broken(&again) { why } else { again })
        }
        done => done,
    }
}

/// Starts both, on what the sandbox runs on here.
fn start(new: Option<&Meta>, fresh: bool) -> anyhow::Result<()> {
    for dir in ["ca", "log", "agents"] {
        std::fs::create_dir_all(path(&[dir]))?;
    }
    private_dirs()?;
    if smol::on() {
        smol::fetch()?;
    }
    let pol = tell_gate(new)?;
    let built = build(new.map(|m| m.agent.as_str()), fresh)?;
    let step = ui::step("Starting the gate and the box");
    down(true);
    let site = pol["sites"]
        .get(0)
        .and_then(Value::as_str)
        .unwrap_or("openherd.ai");
    if smol::on() {
        let started = smol::start()
            .and_then(|()| fill(site))
            .and_then(|()| smol::tried());
        started.map_err(|why| smol::blame(why, &health(site)))?;
    } else {
        containers::start()?;
        fill(site)?;
    }
    step.done_as("The gate and the box are running");
    super::setup::rerun(); // what agents installed beyond their folders, in this new box
    if built {
        prune(); // the box before this one is gone: what its build left can go
    }
    crate::leaving::tidy(new.map(|m| m.name.as_str()));
    Ok(())
}

/// Puts in the box that just started what it gets from here, and waits until it reaches `site`.
fn fill(site: &str) -> anyhow::Result<()> {
    put(
        ".gitconfig",
        "[user]\n\tname = OpenHerd agent\n\temail = agent@openherd.invalid\n",
    )?;
    put_sign_ins()?;
    wait_for_gate(site)
}

/// The page of `site` that says it's up.
fn health(site: &str) -> String {
    format!("https://{}/health", host_of(site))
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

/// Waits for the box to reach `site` through the gate, which takes a moment to open its port
/// after it writes its certificate.
fn wait_for_gate(site: &str) -> anyhow::Result<()> {
    let health = health(site);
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
        "The box can't reach {} through the gate: check your internet, then {}.",
        host_of(site),
        gate_says()
    ))
}

/// Where the person finds what the gate says.
pub(super) fn gate_says() -> String {
    if smol::on() {
        return format!("what the gate said last: {}", smol::said(GATE));
    }
    "`docker logs openherd-gate`".into()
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
/// chooses. One program at a time ([`hold`]): another that starts an agent meanwhile finds the box
/// running.
pub(crate) fn ensure_up(meta: &Meta) -> anyhow::Result<()> {
    let _one = hold()?;
    let _ = smol::mend(); // if it can't, both start again below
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
    if smol::on() {
        smol::down();
    } else {
        containers::down();
    }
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
    if smol::on() && !was_up {
        smol::fetch()?; // the one this OpenHerd comes with: one that runs still needs its own
    }
    build(None, true)?;
    let mut versions = String::new();
    if was_up {
        let _one = hold()?;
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
/// failure. The caller holds the sandbox ([`hold`]), from before it looked at the agents.
pub(crate) fn restart(before: &crate::listen::Before) -> anyhow::Result<()> {
    let started = up(None, false);
    let back = crate::listen::after_restart(before);
    started.and(back)
}
