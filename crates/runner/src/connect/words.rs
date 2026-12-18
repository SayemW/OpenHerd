//! What `openherd connect`, `connections` and `disconnect` say: what is, in a few lines.

use std::collections::BTreeMap;

use super::Got;
use super::store::{Plug, Secret, SignIn};
use crate::listen::Reopened;
use crate::sandbox::Plugged;

/// Every agent app in the box.
const APPS: &str = "Claude Code, Codex, Antigravity, Grok Build, Copilot and OpenCode";

/// What the box made of the connections, and of the agents that run (`reopened`; None when their
/// apps had them already), in a line or a few: each agent `gets` it ("gets it", "loses it").
pub(super) fn boxed(in_box: &Plugged, reopened: Option<&Reopened>, gets: &str) -> String {
    match (in_box, reopened) {
        (Plugged::NoBox, _) => format!("The box isn't running: each agent {gets} when it starts."),
        (Plugged::Failed(why), _) => {
            format!("The box didn't take it ({why}): each agent {gets} when it starts again.")
        }
        (Plugged::Done, None) => "Every agent app in the box had it already.".into(),
        (Plugged::Done, Some(r)) => reopened_lines(r, gets),
    }
}

/// Which agents that run were reopened in their conversations, and which wait to be idle.
fn reopened_lines(r: &Reopened, gets: &str) -> String {
    let mut lines = Vec::new();
    if !r.now.is_empty() {
        lines.push(format!(
            "Reopened in the same conversation: {}.",
            r.now.join(", ")
        ));
    }
    if !r.later.is_empty() {
        lines.push(format!(
            "Reopened in the same conversation once idle (mid-step or in use now): {}.",
            r.later.join(", ")
        ));
    }
    for (name, why) in &r.failed {
        lines.push(format!(
            "{name} wasn't reopened ({why}): it {gets} when its app starts again."
        ));
    }
    if lines.is_empty() {
        lines.push(format!("No agent is running: each {gets} when it starts."));
    }
    lines.join("\n")
}

/// Where a connection's secret goes, in a sentence; empty for none.
fn kept(plug: &Plug, secret: Option<&Secret>) -> String {
    let (Some(secret), Some(header)) = (secret, &plug.header) else {
        return String::new();
    };
    let what = match plug.auth {
        SignIn::OAuth => "Its sign-in stays at the gate, which refreshes it and adds it",
        _ => "The real key stays at the gate, which adds it",
    };
    format!(
        "{what} to the {header} header on requests to {} only. ",
        secret.host
    )
}

/// What `connect` says once it's connected.
pub(super) fn connected(got: &Got) -> String {
    let (plug, secret) = (&got.plug, got.secret.as_ref());
    let name = &plug.name;
    let what = match (&plug.env, plug.auth) {
        (Some(var), _) => {
            format!("{name} is connected: ${var} in every agent's terminal holds a placeholder.")
        }
        (None, SignIn::None) => format!(
            "{name} is connected: every agent app in the box ({APPS}) has {}, an MCP server \
             with no sign-in.",
            plug.url
        ),
        (None, _) => format!(
            "{name} is connected: every agent app in the box ({APPS}) has {}, an MCP server.",
            plug.url
        ),
    };
    let unchecked = if got.unchecked {
        format!("{name} didn't check the key yet.\n")
    } else {
        String::new()
    };
    format!("{what}\n{unchecked}{}", kept(plug, secret))
        .trim_end()
        .to_string()
}

/// What `disconnect` says of `plug`, gone.
pub(super) fn disconnected(plug: &Plug) -> String {
    let secret = match plug.auth {
        SignIn::None => None,
        SignIn::Key => Some("key"),
        SignIn::OAuth => Some("sign-in"),
    };
    let from_box = match &plug.env {
        Some(var) => format!("${var} from every agent's terminal"),
        None => "the server is gone from every agent app in the box".into(),
    };
    match secret {
        Some(what) => format!(
            "{} is disconnected: its {what} is gone from the gate, and {from_box}.",
            plug.name
        ),
        None => format!("{} is disconnected: {from_box}.", plug.name),
    }
}

/// How a connection signs in, in a few words.
fn how(plug: &Plug) -> String {
    let header = plug.header.as_deref().unwrap_or("Authorization");
    let signs_in = match plug.auth {
        SignIn::None => "no sign-in".to_string(),
        SignIn::Key => format!("key in {header}, at the gate"),
        SignIn::OAuth => "OAuth sign-in, at the gate".to_string(),
    };
    match &plug.env {
        Some(var) => format!("API, ${var}, {signs_in}"),
        None => format!("MCP server, {signs_in}"),
    }
}

/// What `connections` says: one line each.
pub(super) fn listed(plugs: &BTreeMap<String, Plug>) -> String {
    if plugs.is_empty() {
        return "Your agents have no connections. openherd connect NAME URL gives them one.".into();
    }
    let wide = |f: fn(&Plug) -> usize| plugs.values().map(f).max().unwrap_or(0);
    let (names, urls) = (wide(|p| p.name.len()), wide(|p| p.url.len()));
    let lines: Vec<String> = plugs
        .values()
        .map(|p| format!("  {:names$}  {:urls$}  {}", p.name, p.url, how(p)))
        .collect();
    format!("Your agents' connections:\n{}", lines.join("\n"))
}
