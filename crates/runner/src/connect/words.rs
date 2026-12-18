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
        _ => "The real key stays at the gate, which adds it",
    };
    format!(
        "{what} to the {header} header on requests to {} only. ",
        secret.host
    )
}

/// What `connect` says once it's connected.
pub(super) fn connected(got: &Got, in_box: &Plugged) -> String {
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
    format!("{what}\n{unchecked}{}{}", kept(plug, secret), boxed(in_box))
}

/// What `disconnect` says of `plug`, gone.
pub(super) fn disconnected(plug: &Plug, in_box: &Plugged) -> String {
    let secret = match plug.auth {
        SignIn::None => None,
        SignIn::Key => Some("key"),
        SignIn::OAuth => Some("sign-in"),
    };
    let from_box = match &plug.env {
        Some(var) => format!("${var} from every agent's terminal"),
        None => "the server is gone from every agent app in the box".into(),
    };
    let gone = match secret {
        Some(what) => format!(
            "{} is disconnected: its {what} is gone from the gate, and {from_box}.",
            plug.name
        ),
        None => format!("{} is disconnected: {from_box}.", plug.name),
    };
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
