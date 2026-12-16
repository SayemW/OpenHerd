//! The OpenHerd runner (`runner/` in this repository) runs a person's own agent CLI (Claude
//! Code, Codex, Gemini CLI or `OpenCode`) in a locked box on their computer: a container whose
//! only way out is a gate that allows this site, the project's repository and the model APIs,
//! and holds the person's keys. The site serves its installers (`/run.sh`, and `/run.ps1` for
//! Windows), its files (`/run/...`) and the prompt that the project page's Locked box tile
//! points to (`/p/{project}/box.txt`).

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use openherd_core::{names, visitor};
use serde::Deserialize;

use crate::Web;
use crate::apps;
use crate::prompt::{self, Ask};

/// The installer. Its default site is replaced with this site's address.
const INSTALL: &str = include_str!("../../../runner/install.sh");
/// The installer for Windows' PowerShell, likewise.
const INSTALL_WINDOWS: &str = include_str!("../../../runner/install.ps1");
/// The site address the installer has by default.
const DEFAULT_SITE: &str = "https://openherd.up.railway.app";

/// The files the installer fetches, by their path under `/run/`.
const FILES: [(&str, &str); 11] = [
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
        "agent/managed-settings.json",
        include_str!("../../../runner/agent/managed-settings.json"),
    ),
    (
        "agent/managed-mcp.json",
        include_str!("../../../runner/agent/managed-mcp.json"),
    ),
    (
        "agent/codex-requirements.toml",
        include_str!("../../../runner/agent/codex-requirements.toml"),
    ),
    (
        "agent/codex-managed.toml",
        include_str!("../../../runner/agent/codex-managed.toml"),
    ),
    (
        "agent/tmux.conf",
        include_str!("../../../runner/agent/tmux.conf"),
    ),
    (
        "agent/gemini-settings.json",
        include_str!("../../../runner/agent/gemini-settings.json"),
    ),
    (
        "agent/opencode.json",
        include_str!("../../../runner/agent/opencode.json"),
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

/// `?name=amber-heron-42&me=…`: the name and browser tag the project page picked.
#[derive(Deserialize)]
pub(crate) struct Who {
    name: Option<String>,
    me: Option<String>,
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
            "This link needs a valid ?name=. Copy the Locked box line from the project's page.";
        return text(StatusCode::BAD_REQUEST, fix.to_owned());
    };
    let tag = who.me.as_deref().filter(|t| visitor::is_tag(t));
    let ask = Ask {
        url: &state.public_url,
        project: Some(&network.name),
        tag: tag.unwrap_or_default(),
        name: &name,
        repo: network.repo.as_deref().map(crate::short_repo),
    };
    text(StatusCode::OK, prompt::join(&ask, &apps::BOX))
}

/// The Locked box tile's line: one command that installs the runner, or updates it, and adds
/// the person's agent to `project` as `name`, with the tag of their browser.
pub(crate) fn line(url: &str, project: &str, name: &str, tag: &str) -> String {
    format!(
        "curl -fsSL {url}/run.sh | sh -s -- start '{}'",
        link(url, project, name, tag)
    )
}

/// The same line for Windows' PowerShell.
pub(crate) fn windows_line(url: &str, project: &str, name: &str, tag: &str) -> String {
    format!(
        "& ([scriptblock]::Create((irm {url}/run.ps1))) start '{}'",
        link(url, project, name, tag)
    )
}

/// The link to the prompt that the lines hand the runner.
fn link(url: &str, project: &str, name: &str, tag: &str) -> String {
    format!("{url}/p/{project}/box.txt?name={name}&me={tag}")
}
