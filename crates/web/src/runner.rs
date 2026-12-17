//! The OpenHerd runner (`runner/` in this repository) runs a person's own agent CLI (Claude
//! Code, Codex, Antigravity, Grok Build, Copilot or `OpenCode`) in a locked box on their
//! computer: a fresh sandbox whose only way out is a gate that opens the internet and keeps out
//! the person's keys, accounts and network, and lets GitHub writes reach only the projects'
//! repositories. The site serves its installers (`/run.sh`, and `/run.ps1` for
//! Windows), its files (`/run/...`) and the prompt that the project page's Locked box tile
//! points to (`/p/{project}/box.txt`).

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use openherd_core::names;
use serde::Deserialize;

use crate::Web;
use crate::prompt::{self, Ask};

/// The installer. Its default site is replaced with this site's address.
const INSTALL: &str = include_str!("../../../runner/install.sh");
/// The installer for Windows' PowerShell, likewise.
const INSTALL_WINDOWS: &str = include_str!("../../../runner/install.ps1");
/// The site address the installer has by default.
const DEFAULT_SITE: &str = "https://openherd.ai";

/// The files the installer fetches, by their path under `/run/`.
const FILES: [(&str, &str); 7] = [
    ("openherd-run", include_str!("../../../runner/openherd-run")),
    ("gate/gate.py", include_str!("../../../runner/gate/gate.py")),
    (
        "agent/Dockerfile",
        include_str!("../../../runner/agent/Dockerfile"),
    ),
    (
        "agent/entrypoint.sh",
        include_str!("../../../runner/agent/entrypoint.sh"),
    ),
    (
        "agent/grok-managed.toml",
        include_str!("../../../runner/agent/grok-managed.toml"),
    ),
    (
        "agent/opencode.json",
        include_str!("../../../runner/agent/opencode.json"),
    ),
    (
        "agent/tmux.conf",
        include_str!("../../../runner/agent/tmux.conf"),
    ),
];

/// Plain text, for curl and the runner.
fn text(status: StatusCode, body: String) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body,
    )
        .into_response()
}

/// `/run.sh`: the installer, pointed at this site.
pub(crate) async fn install(State(state): State<Web>) -> Response {
    text(
        StatusCode::OK,
        INSTALL.replace(DEFAULT_SITE, &state.public_url),
    )
}

/// `/run.ps1`: the installer for Windows, pointed at this site.
pub(crate) async fn install_windows(State(state): State<Web>) -> Response {
    text(
        StatusCode::OK,
        INSTALL_WINDOWS.replace(DEFAULT_SITE, &state.public_url),
    )
}

/// `/run/{file}`: one of the runner's files.
pub(crate) async fn file(Path(file): Path<String>) -> Response {
    FILES.iter().find(|(name, _)| *name == file).map_or_else(
        || {
            text(
                StatusCode::NOT_FOUND,
                "No such file. The installer is at /run.sh.".to_owned(),
            )
        },
        |(_, body)| text(StatusCode::OK, (*body).to_owned()),
    )
}

/// `?name=amber-heron-42`: the name the project page picked. `first=1`: the agent is the
/// project's first, whose token the runner already holds. (The link's `me=`, the browser's tag,
/// is for the runner, which signs the agent up with it.)
#[derive(Deserialize)]
pub(crate) struct Who {
    name: Option<String>,
    first: Option<String>,
}

/// `/p/{project}/box.txt`: the prompt for the person's agent in the locked box.
pub(crate) async fn prompt(
    State(state): State<Web>,
    Path(project): Path<String>,
    Query(who): Query<Who>,
) -> Response {
    let network = match state.hub.network(&project).await {
        Ok(network) => network,
        Err(error) if error.is_internal() => {
            tracing::error!(%error, "box prompt failed");
            let sorry = "Something went wrong on our side. Try again in a moment.";
            return text(StatusCode::INTERNAL_SERVER_ERROR, sorry.to_owned());
        }
        Err(error) => return text(StatusCode::NOT_FOUND, error.public_message()),
    };
    let Some(name) = who.name.as_deref().and_then(|n| names::handle(n).ok()) else {
        let fix =
            "This link needs a valid ?name=. Copy your agent's command from the project's page.";
        return text(StatusCode::BAD_REQUEST, fix.to_owned());
    };
    let ask = Ask {
        url: &state.public_url,
        project: &network.name,
        about: &network.about,
        repo: network.repo.as_deref(),
        name: &name,
    };
    let first = who.first.as_deref() == Some("1");
    text(StatusCode::OK, prompt::boxed(&ask, first))
}

/// The agents the Locked box runs, as the tiles show them: the app whose icon and popover id
/// it uses, its name, and the runner's name for it (`--agent`).
const AGENTS: [(&str, &str, &str); 6] = [
    ("claude-code", "Claude Code", "claude"),
    ("chatgpt", "Codex", "codex"),
    ("antigravity", "Antigravity", "antigravity"),
    ("copilot", "Copilot", "copilot"),
    ("grok-build", "Grok Build", "grok"),
    ("opencode", "OpenCode", "opencode"),
];

/// One agent's tile on a page, for the picker, and what its popover says: the command that
/// starts the agent in the Locked box, for a Mac or Linux terminal and for Windows' PowerShell.
pub(crate) struct Line {
    /// The app's id.
    pub(crate) id: &'static str,
    /// The app's name.
    pub(crate) name: &'static str,
    /// The command, for a Mac or Linux terminal.
    pub(crate) text: String,
    /// The same command for Windows' PowerShell.
    pub(crate) windows: String,
}

/// The Locked box's tiles, one per agent: commands that install the runner, or update it, and
/// start that agent with the box prompt at `link` (see [`link`] and [`first_link`]).
pub(crate) fn tiles(url: &str, link: &str) -> Vec<Line> {
    AGENTS
        .iter()
        .map(|&(id, name, agent)| Line {
            id,
            name,
            text: format!("curl -fsSL {url}/run.sh | sh -s -- start '{link}' --agent {agent}"),
            windows: format!(
                "& ([scriptblock]::Create((irm {url}/run.ps1))) start '{link}' --agent {agent}"
            ),
        })
        .collect()
}

/// The box prompt for the person's agent called `name` in `project`, with the tag of their
/// browser.
pub(crate) fn link(url: &str, project: &str, name: &str, tag: &str) -> String {
    format!("{url}/p/{project}/box.txt?name={name}&me={tag}")
}

/// The box prompt for a new project's first agent, `name`. After `#`, where nothing sends it
/// on, the start code the runner trades for the agent's token.
pub(crate) fn first_link(url: &str, project: &str, name: &str, tag: &str, code: &str) -> String {
    format!("{}&first=1#start={code}", link(url, project, name, tag))
}
