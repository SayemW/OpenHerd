//! `openherd doctor`: checks the setup and says what to fix.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::agents::{CLIS, agents};
use crate::fail::said;
use crate::paths::now;
use crate::run::{BOX, GATE, NET, OUT, WORK, as_agent, home_of, in_box, sh};
use crate::{listen, signin, ui};

use super::image::{box_binary, hash_of, image_hash};
use super::{docker_problem, policy, running};

/// What the checks found: each line says it, and whether all were good.
#[derive(Debug)]
pub(super) struct Checks {
    /// Whether every check so far was good.
    pub(super) good: bool,
}

impl Checks {
    /// A check: ✓ and `yes` when `good`, else ✗ and `no`.
    pub(super) fn check(&mut self, good: bool, yes: &str, no: &str) {
        self.good &= good;
        ui::say(&format!(
            "  {} {}",
            if good { '✓' } else { '✗' },
            if good { yes } else { no }
        ));
    }

    /// A line that's no check: ✓ or · (nothing wrong, just not there yet).
    fn note(good: bool, text: &str) {
        ui::say(&format!("  {} {text}", if good { '✓' } else { '·' }));
    }
}

/// Checks the setup and says what to fix: the exit code.
pub(crate) fn doctor() -> i32 {
    let mut c = Checks { good: true };
    ui::say("Checking your OpenHerd runner…");
    let problem = docker_problem();
    c.check(
        problem.is_none(),
        "Docker is running",
        problem.as_deref().unwrap_or(""),
    );
    if problem.is_some() {
        return 1;
    }
    image(&mut c);
    sign_ins(&mut c);
    if running(GATE) && running(BOX) {
        box_checks(&mut c);
    } else {
        ui::say("  · The box isn't running: `openherd join` or `open` starts it");
    }
    for meta in agents() {
        let name = &meta.name;
        let pid = listen::listener_pid(name);
        c.check(
            pid.is_some(),
            &format!("{name} is listening (pid {})", pid.unwrap_or_default()),
            &format!("{name} isn't listening: run `openherd open {name}`"),
        );
    }
    ui::say(if c.good {
        "All good."
    } else {
        "Fix what's marked ✗, then run `openherd doctor` again."
    });
    i32::from(!c.good)
}

/// Whether the box's image is built, from these files.
fn image(c: &mut Checks) {
    let bytes = box_binary().and_then(|b| Ok(std::fs::read(b)?));
    match bytes {
        Ok(bytes) => {
            let built = image_hash().as_deref() == Some(hash_of(Some(&bytes)).as_str());
            Checks::note(
                built,
                if built {
                    "The box's image is built and current"
                } else {
                    "The box's image isn't built yet: `openherd join` builds it (a few \
                     minutes, once)"
                },
            );
        }
        Err(e) => c.check(false, "", &said(&e)),
    }
}

/// The person's sign-ins: GitHub's, each CLI's, and how long Codex's lasts.
fn sign_ins(c: &mut Checks) {
    let github = signin::github_login();
    let me = github
        .as_ref()
        .and_then(|g| g["login"].as_str())
        .filter(|me| !me.is_empty());
    c.check(
        me.is_some(),
        &format!(
            "GitHub is signed in as {}, for public repositories; the gate holds its key",
            me.unwrap_or_default()
        ),
        "GitHub isn't signed in: run `openherd login github`. Without it, your agent can't \
         push branches or open pull requests",
    );
    for cli in &CLIS {
        let ok = signin::signed_in(cli.id);
        let extra = if cli.id == "opencode" && !signin::has_key("opencode") {
            " (free models)"
        } else {
            ""
        };
        let state = if ok {
            format!("ready{extra}")
        } else {
            signin::sign_in_message(cli.id)
        };
        Checks::note(ok, &format!("{}: {state}", cli.name));
    }
    if let Some(exp) = signin::codex_expiry() {
        let good = exp > now();
        // Whole seconds are all a day needs.
        #[allow(clippy::cast_possible_truncation)]
        let exp = exp as i64;
        c.check(
            good,
            &format!("Codex sign-in is good until {}", day(exp)),
            "Your Codex sign-in has expired: use Codex on this computer once (or `codex login`)",
        );
    }
}

/// The months, as a day names them.
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A day, as "Dec 17", in this computer's time zone.
fn day(secs: i64) -> String {
    let Ok(at) = time::OffsetDateTime::from_unix_timestamp(secs) else {
        return String::new();
    };
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let at = at.to_offset(offset);
    let month = MONTHS[usize::from(u8::from(at.month())) - 1];
    format!("{month} {:02}", at.day())
}

/// The networks a container is on, by name.
fn networks(container: &str) -> BTreeSet<String> {
    let out = sh(&[
        "docker",
        "inspect",
        "-f",
        "{{json .NetworkSettings.Networks}}",
        container,
    ]);
    serde_json::from_str::<Value>(&out.stdout)
        .ok()
        .and_then(|v| v.as_object().map(|m| m.keys().cloned().collect()))
        .unwrap_or_default()
}

/// The running box: its only way out is the gate, no real key is in it, and the gate lets it
/// reach OpenHerd but not this computer.
pub(super) fn box_checks(c: &mut Checks) {
    let internal = sh(&["docker", "network", "inspect", "-f", "{{.Internal}}", NET])
        .stdout
        .trim()
        == "true";
    c.check(
        networks(BOX) == BTreeSet::from([NET.to_string()]) && internal,
        "The box's only network has no route out",
        "The box has a network with a route out: run `openherd stop`, then start again",
    );
    c.check(
        networks(GATE) == BTreeSet::from([NET.to_string(), OUT.to_string()]),
        "No other container can use the gate",
        "The gate shares a network with other containers: run `openherd stop`, then start \
         again",
    );
    let env = sh(&["docker", "inspect", "-f", "{{json .Config.Env}}", BOX]).stdout;
    let homes = sign_ins_in_box();
    let leaked = signin::real_keys()
        .iter()
        .any(|k| env.contains(k.as_str()) || homes.contains(k.as_str()));
    c.check(
        !leaked,
        "No real key in the box",
        "A real key is in the box: run `openherd stop` now",
    );
    apart(c);
    reach(c);
}

/// What the CLIs' sign-ins in the box hold: in the home agents shared, and in each agent's own.
fn sign_ins_in_box() -> String {
    let cat = [
        "sh",
        "-c",
        "cat ~/.codex/auth.json ~/.claude.json ~/.grok/auth.json ~/.copilot/config.json \
         ~/.gemini/antigravity-cli/antigravity-oauth-token* 2>/dev/null",
    ];
    let mut all = in_box(&cat, None).stdout;
    for meta in agents().iter().filter(|m| m.uid.is_some()) {
        all.push_str(&as_agent(&meta.name, &cat, None).stdout);
    }
    all
}

/// Each agent runs as its own user, with a home and folder only it can read.
fn apart(c: &mut Checks) {
    for meta in agents() {
        let name = &meta.name;
        let Some(uid) = meta.uid else {
            Checks::note(
                false,
                &format!("{name} has no user of its own yet: it gets one when it starts"),
            );
            continue;
        };
        let (home, folder) = (home_of(name), format!("{WORK}/{name}"));
        let found = as_agent(name, &["stat", "-c", "%u:%a", &home, &folder], None).stdout;
        let own = format!("{uid}:700");
        c.check(
            found.lines().filter(|l| *l == own).count() == 2,
            &format!("{name} runs as its own user, with a home and folder only it can read"),
            &format!("{name}'s home or folder can be read by others: run `openherd update`"),
        );
    }
}

/// What the gate lets the box reach.
fn reach(c: &mut Checks) {
    let pol = policy();
    let site = pol["sites"]
        .get(0)
        .and_then(Value::as_str)
        .unwrap_or("openherd.ai");
    let code = |url: &str| {
        let args = [
            "curl",
            "-s",
            "-m",
            "20",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            url,
        ];
        in_box(&args, None).stdout
    };
    c.check(
        code(&format!("https://{site}/health")) == "200",
        &format!("The box reaches {site} through the gate"),
        &format!(
            "The box can't reach {site}: check your internet, then `docker logs openherd-gate`"
        ),
    );
    c.check(
        code("http://host.docker.internal") == "403",
        "The gate keeps this computer and your network out (tried host.docker.internal)",
        "The box reached this computer: run `openherd stop` now; the gate isn't working",
    );
}
