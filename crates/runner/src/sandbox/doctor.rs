//! `openherd doctor`: checks the setup and says what to fix.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::agents::{CLIS, agents};
use crate::fail::said;
use crate::paths::now;
use crate::run::{BOX, GATE, NET, OUT, in_box, sh};
use crate::signin::CodexFrom;
use crate::{listen, signin, smol, ui};

use super::gpu::{self, Cards};
use super::image::{box_binary, hash_of, image_hash};
use super::room::Level;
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
            if good {
                ui::marks().tick
            } else {
                ui::marks().cross
            },
            if good { yes } else { no }
        ));
    }

    /// A line that's no check: ✓, or · (nothing wrong: not there yet, or just so).
    fn note(good: bool, text: &str) {
        let mark = if good { ui::marks().tick } else { "·" };
        ui::say(&format!("  {mark} {text}"));
    }
}

/// Checks the setup and says what to fix: the exit code.
pub(crate) fn doctor() -> i32 {
    let mut c = Checks { good: true };
    ui::say(&format!(
        "Checking your OpenHerd runner, {} on {} {}…",
        crate::cli::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    let problem = docker_problem();
    let runs = if smol::on() {
        "The sandbox runs on smolvm, which is here"
    } else {
        "Docker is running"
    };
    c.check(problem.is_none(), runs, problem.as_deref().unwrap_or(""));
    if problem.is_some() {
        return 1;
    }
    if let Some(why) = smol::why_not().filter(|_| !smol::on()) {
        Checks::note(
            false,
            &format!("The sandbox went back to Docker by itself, since smolvm failed: {why}"),
        );
    }
    image(&mut c);
    sign_ins(&mut c);
    if running(GATE) && running(BOX) {
        box_checks(&mut c);
        graphics();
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
    if let Some(room) = super::room::room() {
        match room.level() {
            Level::Short => c.check(false, "", &room.said()),
            level => Checks::note(level == Level::Enough, &room.said()),
        }
    }
    let adding = ui::step("Adding up what OpenHerd takes on disk");
    let usage = super::disk::usage();
    adding.unsaid();
    if let Some(line) = usage {
        Checks::note(false, &line);
    }
    ui::say(&if c.good {
        "All good.".to_string()
    } else {
        let cross = ui::marks().cross;
        format!("Fix what's marked {cross}, then run `openherd doctor` again.")
    });
    i32::from(!c.good)
}

/// Whether the box's image is built, from these files.
fn image(c: &mut Checks) {
    let bytes = box_binary().and_then(|b| Ok(std::fs::read(b)?));
    match bytes {
        Ok(bytes) => {
            let (current, said) = image_state(image_hash().as_deref(), &hash_of(Some(&bytes)));
            Checks::note(current, said);
        }
        Err(e) => c.check(false, "", &said(&e)),
    }
}

/// What the box's image is: none yet, built from an older openherd's files, or current.
fn image_state(built_from: Option<&str>, these: &str) -> (bool, &'static str) {
    match built_from {
        None => (
            false,
            "The box's image isn't built yet: `openherd join` builds it (a few minutes, once)",
        ),
        Some(hash) if hash == these => (true, "The box's image is built and current"),
        Some(_) => (
            false,
            "The box's image is from an older openherd: `openherd update` builds the new one \
             and restarts your agents in their conversations",
        ),
    }
}

/// The person's sign-ins: GitHub's, each CLI's (and whether its usage has run out, as an agent's
/// terminal shows), and how long Codex's lasts.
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
        "GitHub isn't signed in: run `openherd login github`. Without it, no agent can join, \
         push branches or open pull requests",
    );
    let spent = listen::spent_agents();
    for cli in &CLIS {
        let ok = signin::signed_in(cli.id);
        let extra = if cli.id == "opencode" && !signin::has_key("opencode") {
            " (free models)"
        } else {
            ""
        };
        let ran_out = spent
            .iter()
            .find(|(meta, _)| meta.agent == cli.id)
            .map(|(meta, s)| (meta.name.as_str(), s.when()));
        let (good, state) = if ok {
            ready(extra, ran_out)
        } else {
            (false, signin::sign_in_message(cli.id))
        };
        Checks::note(good, &format!("{}: {state}", cli.name));
    }
    if let Some((exp, from)) = signin::codex_expiry() {
        codex_check(c, exp, from);
    }
}

/// What doctor says of an app the person is signed in to (`extra` after it): ready, unless an
/// agent's terminal shows its usage has run out (`ran_out`: the agent, and when the app says it
/// comes back). Whether it's ready, and the words.
pub(super) fn ready(extra: &str, ran_out: Option<(&str, String)>) -> (bool, String) {
    match ran_out {
        Some((agent, when)) => (
            false,
            format!("signed in{extra}, but {agent}'s terminal shows its usage has run out{when}"),
        ),
        None => (true, format!("ready{extra}")),
    }
}

/// What doctor says of the person's own Codex sign-in once it expired: their Codex refreshes it.
pub(super) const CODEX_OWN_EXPIRED: &str =
    "Your Codex sign-in has expired: use Codex on this computer once (or `codex login`)";

/// What doctor says of the sign-in `openherd login codex` made once its access token expired:
/// the gate refreshes it, so that's no problem unless the refresh fails.
pub(super) const CODEX_LOGIN_EXPIRED: &str = "Your Codex sign-in (`openherd login codex`) has \
     expired: the gate refreshes it at Codex's next call. If Codex still can't sign in, run \
     `openherd login codex` again";

/// How long Codex's sign-in lasts (`exp`), and what to do once it ended, for where it comes from.
pub(super) fn codex_check(c: &mut Checks, exp: f64, from: CodexFrom) {
    let good = exp > now();
    // Whole seconds are all a day needs.
    #[allow(clippy::cast_possible_truncation)]
    let until = format!("Codex sign-in is good until {}", day(exp as i64));
    match from {
        CodexFrom::Own => c.check(good, &until, CODEX_OWN_EXPIRED),
        CodexFrom::Login => Checks::note(good, if good { &until } else { CODEX_LOGIN_EXPIRED }),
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

/// The running box's graphics cards, if this computer has any that Docker sees.
pub(super) fn graphics() {
    if let Some(names) = gpu::in_the_box() {
        Checks::note(true, &format!("The box has your graphics card: {names}"));
    } else if !Cards::here().none() {
        Checks::note(
            false,
            "The box doesn't have your graphics card: `openherd update` shares it, or says why \
             Docker can't",
        );
    }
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

/// The box's ways out on smolvm: none but the gate. A machine with a network may show no card, so
/// this tries one: an address on the internet, past the gate.
fn machine_networks(c: &mut Checks) {
    let straight = [
        "curl",
        "-s",
        "--noproxy",
        "*",
        "-m",
        "3",
        "-o",
        "/dev/null",
        "http://1.1.1.1",
    ];
    c.check(
        !in_box(&straight, None).ok(),
        "The box has no network: its only way out is the gate",
        "The box has a network: run `openherd stop`, then start again",
    );
}

/// The box's and the gate's networks in Docker.
fn container_networks(c: &mut Checks) {
    let shut = r#"{{.Internal}} {{index .Options "com.docker.network.bridge.inhibit_ipv4"}}"#;
    let internal = sh(&["docker", "network", "inspect", "-f", shut, NET])
        .stdout
        .trim()
        == "true true";
    c.check(
        networks(BOX) == BTreeSet::from([NET.to_string()]) && internal,
        "The box's only network has no route out, and no address on this computer",
        "The box has a network with a route out: run `openherd stop`, then start again",
    );
    c.check(
        networks(GATE) == BTreeSet::from([NET.to_string(), OUT.to_string()]),
        "No other container can use the gate",
        "The gate shares a network with other containers: run `openherd stop`, then start \
         again",
    );
}

/// The running box: its only way out is the gate, no real key is in it, and the gate lets it
/// reach OpenHerd but not this computer.
pub(super) fn box_checks(c: &mut Checks) {
    let env = if smol::on() {
        machine_networks(c);
        in_box(&["env"], None).stdout
    } else {
        container_networks(c);
        sh(&["docker", "inspect", "-f", "{{json .Config.Env}}", BOX]).stdout
    };
    let home = in_box(
        &[
            "sh",
            "-c",
            "cat ~/.codex/auth.json ~/.claude.json ~/.grok/auth.json ~/.copilot/config.json \
             ~/.gemini/antigravity-cli/antigravity-oauth-token* ~/.codex/config.toml \
             ~/.copilot/mcp-config.json ~/.config/opencode/opencode.json ~/.grok/config.toml \
             ~/.gemini/config/mcp_config.json ~/.config/openherd/connections.json 2>/dev/null",
        ],
        None,
    )
    .stdout;
    let leaked = signin::real_keys()
        .iter()
        .any(|k| env.contains(k.as_str()) || home.contains(k.as_str()));
    c.check(
        !leaked,
        "No real key in the box",
        "A real key is in the box: run `openherd stop` now",
    );
    reach(c);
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
            "The box can't reach {site}: check your internet, then {}",
            super::up::gate_says()
        ),
    );
    c.check(
        code("http://host.docker.internal") == "403",
        "The gate keeps this computer and your network out (tried host.docker.internal)",
        "The box reached this computer: run `openherd stop` now; the gate isn't working",
    );
}

#[cfg(test)]
mod tests {
    use super::image_state;

    #[test]
    fn an_image_from_an_older_openherd_is_not_one_that_isnt_built() {
        let (none, not_built) = image_state(None, "new");
        let (older, from_older) = image_state(Some("old"), "new");
        let (current, _) = image_state(Some("new"), "new");
        assert!(!none && !older && current);
        assert_ne!(not_built, from_older);
    }
}
