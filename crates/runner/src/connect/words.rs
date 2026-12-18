//! What `openherd connect`, `connections` and `disconnect` say: what is, in a few lines.

use std::collections::BTreeMap;

use super::Got;
use super::store::{Plug, Secret, SignIn};
use crate::sandbox::Plugged;

/// Every agent app in the box.
const APPS: &str = "Claude Code, Codex, Antigravity, Grok Build, Copilot and OpenCode";

/// What the box made of the connections, in a sentence.
fn boxed(in_box: &Plugged) -> String {
    match in_box {
        Plugged::Done => "Agents that are running get it when their app starts again.".into(),
        Plugged::NoBox => "The box isn't running: each agent gets it when it starts.".into(),
        Plugged::Failed(why) => {
            format!("The box didn't take it ({why}): each agent gets it when it starts again.")
        }
    }
}

/// Where a connection's secret goes, in a sentence; empty for none.
fn kept(plug: &Plug, secret: Option<&Secret>) -> String {
    let (Some(secret), Some(header)) = (secret, &plug.header) else {
        return String::new();
    };
    let what = match plug.auth {
        SignIn::OAuth => "Its sign-in stays at the gate, which refreshes it and adds it",
        _ => "Its key stays at the gate, which adds it",
    };
    format!(
        "{what} in the {header} header on requests to {} only; the box holds a placeholder. ",
        secret.host
    )
}

/// What `connect` says once it's connected.
pub(super) fn connected(got: &Got, in_box: &Plugged, old_gate: bool) -> String {
    let (plug, secret) = (&got.plug, got.secret.as_ref());
    let what = match (&plug.env, plug.auth) {
        (Some(var), _) => format!(
            "{} is connected: in every agent's terminal, ${var} holds a placeholder for its key.",
            plug.name
        ),
        (None, SignIn::None) => format!(
            "{} is connected: {}, an MCP server with no sign-in, is in every agent app in the box \
             ({APPS}).",
            plug.name, plug.url
        ),
        (None, _) => format!(
            "{} is connected: {}, an MCP server, is in every agent app in the box ({APPS}).",
            plug.name, plug.url
        ),
    };
    let unchecked = match (secret.filter(|_| got.unchecked), plug.mcp()) {
        (None, _) => String::new(),
        (Some(secret), true) => format!(
            "{} didn't check the key yet: it answers without one too.\n",
            secret.host
        ),
        (Some(secret), false) => format!(
            "{} didn't check the key yet: the gate sends it on agents' requests only.\n",
            secret.host
        ),
    };
    let mut said = format!("{what}\n{unchecked}{}{}", kept(plug, secret), boxed(in_box));
    if old_gate {
        said.push_str(
            "\nThe gate here runs an older openherd, which adds no connection's key: \
             `openherd update` starts a new one.",
        );
    }
    said
}

/// What `disconnect` says.
pub(super) fn disconnected(name: &str, in_box: &Plugged) -> String {
    let gone = format!(
        "{name} is disconnected: its key or sign-in is gone from the gate, and it from every \
         agent app in the box."
    );
    match in_box {
        Plugged::Done => {
            format!("{gone} Agents that are running lose it when their app starts again.")
        }
        other => format!("{gone} {}", boxed(other).replace("gets it", "loses it")),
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
