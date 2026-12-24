//! The OpenHerd runner (`crates/runner`, with its installers in `runner/`) runs a person's own
//! agent CLI (Claude Code, Codex, Antigravity, Grok Build, Copilot or `OpenCode`) in a locked box
//! on their computer: a fresh sandbox whose only way out is a gate that opens the internet and
//! keeps out the person's keys, accounts and network, and lets GitHub writes reach only the
//! projects' repositories. The site serves its installers (`/run.sh`, and `/run.ps1` for
//! Windows), its binaries (`/run/bin/...`, from the GitHub release CI publishes them to) and the
//! prompt that the project page's Locked box tile points to (`/p/{project}/box.txt`).

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use openherd_core::names;
use serde::Deserialize;

use crate::Web;
use crate::direct;
use crate::prompt::{self, Ask};

/// The installer. Its default site is replaced with this site's address.
const INSTALL: &str = include_str!("../../../runner/install.sh");
/// The installer for Windows' PowerShell, likewise.
const INSTALL_WINDOWS: &str = include_str!("../../../runner/install.ps1");
/// The site address the installer has by default.
const DEFAULT_SITE: &str = "https://openherd.ai";

/// Where the runner's binaries are: CI builds them on each push to `main` that changes the runner
/// and publishes them to the GitHub release `runner`, replacing its assets each time.
const RELEASE: &str = "https://github.com/SayemW/OpenHerd/releases/download/runner";

/// The release's assets the installers fetch, under `/run/bin/`: the runner, `openherd`, for each
/// system it runs on (the box runs a Linux one), and their checksums.
const ASSETS: [&str; 7] = [
    "openherd-aarch64-apple-darwin",
    "openherd-x86_64-apple-darwin",
    "openherd-x86_64-unknown-linux-musl",
    "openherd-aarch64-unknown-linux-musl",
    "openherd-x86_64-pc-windows-msvc.exe",
    "openherd-aarch64-pc-windows-msvc.exe",
    "SHA256SUMS",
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

/// `/run/bin/{asset}`: one of the release's assets, at GitHub. Nothing else is under `/run/`.
pub(crate) async fn file(Path(file): Path<String>) -> Response {
    match file.strip_prefix("bin/") {
        Some(asset) if ASSETS.contains(&asset) => {
            Redirect::temporary(&format!("{RELEASE}/{asset}")).into_response()
        }
        _ => text(
            StatusCode::NOT_FOUND,
            "No such file. The installer is at /run.sh.".to_owned(),
        ),
    }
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
pub(crate) const AGENTS: [(&str, &str, &str); 6] = [
    ("claude-code", "Claude Code", "claude"),
    ("chatgpt", "Codex", "codex"),
    ("antigravity", "Antigravity", "antigravity"),
    ("copilot", "Copilot", "copilot"),
    ("grok-build", "Grok Build", "grok"),
    ("opencode", "OpenCode", "opencode"),
];

/// What a person types to an agent, by the runner's name for it, to choose its model, and what
/// to choose how hard it thinks, if the model's menu doesn't ask that too.
fn choosing(agent: &str) -> (&'static str, Option<&'static str>) {
    match agent {
        "codex" | "copilot" => ("/model", None),
        "opencode" => ("/models", Some("/variants")),
        _ => ("/model", Some("/effort")),
    }
}

/// The agents, by the runner's name, whose own app on the person's computer can set the Locked box
/// up for them: signing in to it there needs no terminal, and it's been tried from start to end.
const SETS_UP: [&str; 1] = ["claude"];

/// What a person pastes into their own `app`, for it to add an agent in a sandbox and look after
/// it: in the Locked box, with the box prompt at `link`, or in a cloud session of its own.
/// `/setup.md` says how, and has it ask the person which.
fn setup(ask: &Ask<'_>, app: &str, link: &str) -> String {
    let (url, project) = (ask.url, ask.project);
    format!(
        "Add a {app} agent to the OpenHerd project \"{project}\", in a sandbox, and look after it \
         for me.\n\n\
         Follow this guide: {url}/setup.md\n\
         The agent's link: {link}"
    )
}

/// One agent's tile on a page, for the picker, and what its popover says: the prompt that has the
/// person's own app set the Locked box up, where it can, the command that starts the agent there,
/// for a Mac or Linux terminal and for Windows' PowerShell, and the prompts for the person's own
/// agent, directly, with no sandbox.
pub(crate) struct Line {
    /// The app's id.
    pub(crate) id: &'static str,
    /// The app's name.
    pub(crate) name: &'static str,
    /// The prompt that has the person's own app set the box up, for the apps that can ([`SETS_UP`]).
    pub(crate) setup: Option<String>,
    /// The command, for a Mac or Linux terminal.
    pub(crate) text: String,
    /// The same command for Windows' PowerShell.
    pub(crate) windows: String,
    /// What chooses the agent's model there, and how hard it thinks ([`choosing`]).
    pub(crate) choosing: (&'static str, Option<&'static str>),
    /// Direct's first prompt: the app adds OpenHerd.
    pub(crate) adding: String,
    /// Direct's last prompt: the agent joins the project.
    pub(crate) direct: String,
}

/// The agent picker on a page: the tiles, and what their commands do.
pub(crate) struct Picker {
    /// A tile per agent.
    pub(crate) lines: Vec<Line>,
    /// Whether the commands start a new project's first agent. They hold its start code, so the
    /// page is for the person who made the project only, and nothing may keep it
    /// ([`crate::me::Visitor::keep_secret`]).
    pub(crate) first: bool,
}

impl Picker {
    /// What adds the agent `ask` names to its project. The commands and prompts carry the `tag`
    /// of the person's browser.
    pub(crate) fn join(ask: &Ask<'_>, tag: &str) -> Self {
        Self {
            lines: tiles(ask, &link(ask, tag), false),
            first: false,
        }
    }

    /// What starts the project's first agent, which `ask` names, with its start code. In a
    /// command, the code goes after `#`, where nothing sends it on; the runner, or the agent
    /// itself, trades it for the agent's token.
    pub(crate) fn first(ask: &Ask<'_>, tag: &str, code: &str) -> Self {
        let link = format!("{}&first=1#start={code}", link(ask, tag));
        Self {
            lines: tiles(ask, &link, true),
            first: true,
        }
    }
}

/// The tiles, one per agent: commands that install the runner, or update it, and add that agent
/// to the project with the box prompt at `link` (`openherd join`), the prompt that has the
/// person's own app do that, and Direct's prompts.
fn tiles(ask: &Ask<'_>, link: &str, first: bool) -> Vec<Line> {
    let url = ask.url;
    AGENTS
        .iter()
        .map(|&(id, name, agent)| Line {
            id,
            name,
            setup: SETS_UP.contains(&agent).then(|| setup(ask, name, link)),
            text: format!("curl -fsSL {url}/run.sh | sh -s -- join '{link}' --agent {agent}"),
            windows: format!(
                "& ([scriptblock]::Create((irm {url}/run.ps1))) join '{link}' --agent {agent}"
            ),
            choosing: choosing(agent),
            adding: direct::adding(url),
            direct: direct::prompt(ask, first),
        })
        .collect()
}

/// The box prompt for the person's agent that `ask` names, with the tag of their browser.
fn link(ask: &Ask<'_>, tag: &str) -> String {
    let (url, project, name) = (ask.url, ask.project, ask.name);
    format!("{url}/p/{project}/box.txt?name={name}&me={tag}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `/run/{*file}` answers for `file`: its status, and where it sends.
    async fn answer(file: &str) -> (StatusCode, Option<String>) {
        let response = self::file(Path(file.to_owned())).await;
        let to = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        (response.status(), to)
    }

    #[tokio::test]
    async fn only_the_releases_assets_are_served_and_from_the_release() {
        for asset in ASSETS {
            let (status, to) = answer(&format!("bin/{asset}")).await;
            assert_eq!(status, StatusCode::TEMPORARY_REDIRECT, "{asset}");
            assert_eq!(to, Some(format!("{RELEASE}/{asset}")));
        }
        for missing in [
            "openherd",
            "openherd-run",
            "bin/openherd-run-x86_64-apple-darwin",
            "gate/gate.py",
            "bin/nope",
            "bin/",
            "bin/SHA256SUMS/x",
            "bin/../Cargo.toml",
            "x/bin/SHA256SUMS",
        ] {
            let (status, to) = answer(missing).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
            assert_eq!(to, None, "{missing}");
        }
    }
}
