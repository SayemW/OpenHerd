//! `say`, `status`, `logs`, `leave` and `stop`: the person's commands for their agents.

use serde_json::Value;

use super::clock;
use super::goodbye::goodbye;
use super::process::{halt_listener, listener_pid};
use super::spent::spent;
use super::strays::last_out;
use super::terminal::{asking, look, tail, type_in, working};
use super::window::{window, window_open};
use crate::agents::{Meta, agent_key, agents, cli_name, lately_left, pick};
use crate::fail::stop;
use crate::leaving::{forget, leave_project};
use crate::paths::{ago, host_of, path};
use crate::run::{BOX, GATE, in_box};
use crate::sandbox::{down, ensure_up, launch, policy, running};
use crate::ui;

/// Waits up to `limit` seconds for the agent's terminal to run with the agent idle, and no key
/// pressed in it for `quiet_needed` seconds: its screen then, or None.
pub(crate) fn wait_idle(meta: &Meta, limit: f64, quiet_needed: f64) -> Option<String> {
    let began = clock::now();
    while clock::now() - began < limit {
        let (screen, quiet) = look(&meta.name);
        if let Some(screen) = screen
            && !working(meta, &screen)
            && quiet >= quiet_needed
        {
            return Some(screen);
        }
        clock::sleep(2.0);
    }
    None
}

/// Makes sure the box, the agent's terminal and its listener run, as they were.
pub(crate) fn bring_back(meta: &Meta) -> anyhow::Result<()> {
    ensure_up(meta)?;
    if look(&meta.name).0.is_none() {
        launch(meta, None)?;
    }
    super::spawn_listener(&meta.name)
}

/// Types the person's words into the agent's terminal, and waits for its answer (shown if `show`).
pub(crate) fn say(meta: &Meta, text: &str, show: bool) -> anyhow::Result<()> {
    let name = &meta.name;
    if look(name).0.is_none() {
        bring_back(meta)?;
        clock::sleep(3.0);
    }
    if wait_idle(meta, 600.0, 0.0).is_none() {
        return Err(stop!(
            "{name} has been working for 10 minutes; try again later, or open it: openherd \
             open {name}"
        ));
    }
    if look(name).0.as_deref().and_then(asking).is_some() {
        return Err(stop!(
            "{name} is asking you something in its terminal. Answer it there: openherd open \
             {name}"
        ));
    }
    type_in(meta, text);
    let began = clock::now();
    while clock::now() - began < 30.0 {
        // until it starts
        if look(name).0.is_some_and(|screen| working(meta, &screen)) {
            break;
        }
        clock::sleep(1.0);
    }
    if let Some(screen) = wait_idle(meta, 1800.0, 0.0)
        && show
    {
        let lines = tail(Some(&screen), 25);
        ui::say(&ui::quoted(lines.iter().map(String::as_str), 150));
    }
    Ok(())
}

/// The first line of `status`: whether the box and the gate run, and what they let agents do.
fn box_status(is_up: bool) -> String {
    if !is_up {
        return "Box and gate: stopped".into();
    }
    let rules = policy();
    let repos: Vec<&str> = rules
        .get("repos")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |r| r.iter().filter_map(Value::as_str).collect());
    let repos = if repos.is_empty() {
        "no project repository".to_string()
    } else {
        repos.join(", ")
    };
    format!(
        "Box and gate: running\n  GitHub: changes in {repos} and your forks\n          pull \
         requests, issues, comments and forks anywhere"
    )
}

/// What `status` says of an agent: its terminal, window and listener, whether its app's usage
/// has run out, and its last lines.
pub(crate) fn agent_status(meta: &Meta, is_up: bool) -> String {
    let name = &meta.name;
    let pid = listener_pid(name);
    let screen = if is_up { look(name).0 } else { None };
    let ran_out = screen.as_deref().and_then(|s| spent(meta, s));
    let state = match screen.as_deref() {
        None => "not running",
        Some(_) if ran_out.is_some() => "out of usage",
        Some(s) if working(meta, s) => "working",
        Some(s) if asking(s).is_some() => "asks you something",
        Some(_) => "waiting",
    };
    let win = if window_open(name) {
        "open"
    } else if window(name).is_some_and(|w| !w.is_empty()) {
        "closed"
    } else {
        "none"
    };
    let listening = pid.map_or_else(|| "no".to_string(), |pid| format!("yes, pid {pid}"));
    let mut lines = vec![
        format!("\n{name}  ({}, {})", cli_name(meta), meta.project),
        format!("  terminal: {state}   window: {win}   listening: {listening}"),
    ];
    if let Some(ran_out) = ran_out {
        lines.push(format!("  {}", ran_out.said()));
    }
    let shown = tail(screen.as_deref(), 6);
    if !shown.is_empty() {
        lines.push(ui::quoted(shown.iter().map(String::as_str), 150));
    }
    lines.join("\n")
}

/// What runs, and the last lines each agent wrote.
#[allow(clippy::unnecessary_wraps)] // as every command the command line runs
pub(crate) fn status() -> anyhow::Result<()> {
    let is_up = running(GATE) && running(BOX);
    ui::say(&box_status(is_up));
    if let Some(update) = crate::update::auto_status() {
        ui::say(&update);
    }
    let all = agents();
    for meta in &all {
        ui::say(&agent_status(meta, is_up));
    }
    let left = lately_left();
    if !left.is_empty() {
        ui::say("\nLeft their project. To bring one back: openherd open NAME");
        for (when, m) in &left {
            let (name, cli, project) = (&m.name, cli_name(m), &m.project);
            ui::say(&format!("  {name}  ({cli}, {project})  {}", ago(*when)));
        }
    } else if all.is_empty() {
        ui::say(
            "No agents yet. On a project's page, click Help build and paste the command it gives.",
        );
    }
    Ok(())
}

/// `openherd logs`: the agent's terminal further back, or the gate's last `n` decisions (`gate`).
pub(crate) fn logs(name: Option<&str>, n: usize) -> anyhow::Result<()> {
    if name == Some("gate") {
        let log = path(&["log", "requests.jsonl"]);
        let text = [crate::paths::older(&log), log]
            .iter()
            .map(|f| std::fs::read_to_string(f).unwrap_or_default())
            .collect::<String>();
        let lines: Vec<&str> = text.lines().collect();
        let last = &lines[lines.len().saturating_sub(n)..];
        if !last.is_empty() {
            ui::say(&last.join("\n"));
        }
        return Ok(());
    }
    let meta = pick(name)?;
    let back = [
        "tmux",
        "capture-pane",
        "-p",
        "-t",
        &meta.name,
        "-S",
        "-2000",
    ];
    let out = in_box(&back, None);
    if out.stdout.is_empty() {
        ui::say(&format!(
            "{0}'s terminal isn't running: openherd open {0}",
            meta.name
        ));
    } else {
        ui::say(out.stdout.trim_end());
    }
    Ok(())
}

/// `openherd leave`: the agent leaves its project ([`take_off`]), and the last one out stops the
/// box.
pub(crate) fn leave(name: Option<&str>) -> anyhow::Result<()> {
    let meta = pick(name)?;
    if !take_off(&meta)? {
        let (name, project) = (&meta.name, &meta.project);
        return Err(stop!(
            "{name} is stopped, but {} couldn't be reached to take it off {project}. Run \
             `openherd leave {name}` again when you're online.",
            host_of(&meta.site)
        ));
    }
    last_out();
    Ok(())
}

/// Stops the agent and takes it off its project. Once it has finished its current step, it hears
/// it's leaving and may post a last message, unless it can't answer (`goodbye`), which the person
/// is told; either way the runner takes it off the project on OpenHerd and stops its terminal and
/// listener. False when OpenHerd couldn't be reached: it's stopped, and its record and its key
/// stay here, to take it off later.
pub(crate) fn take_off(meta: &Meta) -> anyhow::Result<bool> {
    let (name, project) = (&meta.name, &meta.project);
    let leaving = ui::step(&format!("{name} is leaving {project}"));
    let token = agent_key(meta);
    halt_listener(name)?; // before it's asked, so the listener doesn't tidy up meanwhile
    if token.is_some()
        && let Err(why) = goodbye(meta)
    {
        // Under the step that says who leaves what.
        ui::say(&format!("    It leaves without a last message: {why}."));
    }
    // One that never signed up has nothing to leave.
    if !token.as_deref().is_none_or(|t| leave_project(meta, t)) {
        in_box(&["tmux", "kill-session", "-t", name], None);
        return Ok(false);
    }
    forget(meta)?;
    // It signed up, and its key has gone from here since: nothing can take it off now.
    let left = if token.is_none() && meta.key.is_some() {
        format!("can't leave {project}, as its key isn't here: it may still be listed there")
    } else {
        format!("has left {project}")
    };
    leaving.done_as(&format!("{name} {left}"));
    Ok(true)
}

/// Stops every agent's terminal and listener, the box and the gate.
#[allow(clippy::unnecessary_wraps)] // as every command the command line runs
pub(crate) fn stop_all() -> anyhow::Result<()> {
    for meta in agents() {
        match halt_listener(&meta.name) {
            Ok(Some(pid)) => ui::say(&format!(
                "Stopped the listener for {} (pid {pid}).",
                meta.name
            )),
            Ok(None) => {}
            Err(e) => ui::say(&format!("{e:#}")),
        }
    }
    down(false);
    Ok(())
}
