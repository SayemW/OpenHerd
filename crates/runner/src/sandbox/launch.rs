//! Each agent's terminal in the box: its folder's OpenHerd key (a placeholder), OpenHerd's MCP
//! server added to its CLI, and its CLI started in tmux, with Home's tabs on the bar; or started
//! again in place of the one that runs, so its CLI reads the box's settings anew.

use std::time::{Duration, Instant};

use crate::agents::{Meta, agents, cli_name};
use crate::fail::stop;
use crate::run::{MCP, WORK, in_box, last_chars};

use super::BOX_BIN;
use super::session::Cfg;

/// The commands, run in the agent's folder before its CLI starts, that add OpenHerd's MCP server
/// (at `url`) to that CLI with the agent's own placeholder key `token`, which only the gate turns
/// into its real key. Claude Code keeps it per folder. Codex and Grok keep one config for the box
/// that reads the key from `OPENHERD_TOKEN`, which each agent's terminal sets to its own
/// (`session`); so does `OpenCode`'s (`seed`), and Copilot gets it each time it starts
/// (`session`). Antigravity expands no variables in its one config for the box, so it gets the
/// server only while it's the box's only Antigravity agent (`alone`), and plain calls otherwise.
pub(super) fn mcp_commands(agent: &str, url: &str, token: &str, alone: bool) -> Vec<Vec<String>> {
    if url.is_empty() || token.is_empty() {
        return Vec::new();
    }
    let header = format!("Authorization: Bearer {token}");
    let cmds: Vec<Vec<&str>> = match agent {
        "claude" => vec![
            vec!["claude", "mcp", "remove", "-s", "local", MCP],
            vec![
                "claude",
                "mcp",
                "add",
                "-s",
                "local",
                "--transport",
                "http",
                MCP,
                url,
                "--header",
                &header,
            ],
        ],
        "codex" => vec![vec![
            "codex",
            "mcp",
            "add",
            MCP,
            "--url",
            url,
            "--bearer-token-env-var",
            "OPENHERD_TOKEN",
        ]],
        "grok" => vec![vec![
            "grok",
            "mcp",
            "add",
            "--transport",
            "http",
            "--header",
            "Authorization: Bearer ${OPENHERD_TOKEN}",
            MCP,
            url,
        ]],
        "antigravity" if alone => vec![
            vec!["agy", "mcp", "remove", MCP],
            vec!["agy", "mcp", "add", "-H", &header, MCP, url],
        ],
        "antigravity" => vec![vec!["agy", "mcp", "remove", MCP]],
        _ => Vec::new(),
    };
    cmds.into_iter()
        .map(|c| c.into_iter().map(String::from).collect())
        .collect()
}

/// What the agent's folder holds as its OpenHerd key: a placeholder, or empty for none.
pub(crate) fn folder_token(meta: &Meta) -> String {
    let out = in_box(
        &["cat", &format!("{WORK}/{}/.openherd/token", meta.name)],
        None,
    );
    if out.ok() {
        out.stdout.trim().to_string()
    } else {
        String::new()
    }
}

/// Gives the agent's folder its OpenHerd key's placeholder, which works only through the gate,
/// where the real key is kept. Its record here keeps the placeholder too (`meta.key`; see
/// `agents::agent_key`).
// A box that couldn't take it doesn't stop the start: the record keeps the placeholder, and the
// key it stands for is kept at the gate already (a start code works once).
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn put_token(meta: &mut Meta, placeholder: &str) -> anyhow::Result<()> {
    meta.key = Some(placeholder.to_string());
    let folder = format!("{WORK}/{}/.openherd", meta.name);
    in_box(
        &[
            "sh",
            "-c",
            r#"mkdir -p "$1" && umask 077 && echo "*" > "$1/.gitignore" && printf "%s\n" "$2" > "$1/token""#,
            "sh",
            &folder,
            placeholder,
        ],
        None,
    );
    Ok(())
}

/// Readies the agent's folder before its CLI starts: the box's settings for its CLI, and
/// OpenHerd's MCP server added with its placeholder key (see [`mcp_commands`]). The server's
/// address, or empty while the folder holds no placeholder.
fn ready_folder(meta: &Meta, folder: &str) -> String {
    in_box(&["mkdir", "-p", &format!("{folder}/.openherd")], None);
    let token = folder_token(meta);
    // Never a real key in a config.
    let token = if token.starts_with("herd_gate_") {
        token
    } else {
        String::new()
    };
    let url = if token.is_empty() {
        String::new()
    } else {
        format!("{}/mcp", meta.site)
    };
    in_box(&[BOX_BIN, "box", "seed", &meta.agent, folder, &url], None);
    let alone = agents().iter().filter(|m| m.agent == meta.agent).count() <= 1;
    for cmd in mcp_commands(&meta.agent, &url, &token, alone) {
        let words: Vec<&str> = cmd.iter().map(String::as_str).collect();
        in_box(&words, Some(folder));
    }
    // The person's connections, in its app (`openherd connect`).
    crate::connect::to_box(Some(&meta.agent));
    url
}

/// Starts the agent's terminal in the box: its CLI, in its own folder, in tmux, so a window on
/// this computer can show it, with OpenHerd's MCP server added. A new agent starts a new
/// conversation with `text`; one that had a conversation goes on with it, hearing `text` if
/// given.
pub(crate) fn launch(meta: &Meta, text: Option<&str>) -> anyhow::Result<()> {
    let folder = format!("{WORK}/{}", meta.name);
    let url = ready_folder(meta, &folder);
    start(meta, &folder, url, text)
}

/// Starts the agent's terminal again, in place of the one that runs: readied as `launch` readies
/// it, and then its CLI goes on with its conversation, with the box's settings as they are now.
/// The old terminal stops only once the new one is ready to start, and the new one starts once
/// the old one's CLI has quit (see [`stop_terminal`]).
pub(crate) fn relaunch(meta: &Meta) -> anyhow::Result<()> {
    let folder = format!("{WORK}/{}", meta.name);
    let url = ready_folder(meta, &folder);
    stop_terminal(&meta.name);
    start(meta, &folder, url, None)
}

/// How long a stopped terminal's CLI gets to quit before the new one starts all the same.
const QUITTING: Duration = Duration::from_secs(10);

/// Stops the agent's terminal and waits, for up to [`QUITTING`], until its CLI has quit. A CLI
/// takes a moment to quit once its terminal is gone (Antigravity half a second), and holds its
/// conversation until then: one started sooner finds that conversation open.
fn stop_terminal(name: &str) {
    let pane = in_box(&["tmux", "display", "-p", "-t", name, "#{pane_pid}"], None);
    let cli = if pane.ok() {
        in_box(&["pgrep", "-P", pane.stdout.trim()], None).stdout
    } else {
        String::new()
    };
    in_box(&["tmux", "kill-session", "-t", name], None);
    let pids = cli.split_whitespace().collect::<Vec<_>>().join(",");
    if pids.is_empty() {
        return;
    }
    let began = Instant::now();
    while began.elapsed() < QUITTING && in_box(&["ps", "-p", &pids], None).ok() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Starts the agent's terminal in its readied folder, OpenHerd's MCP server at `url`, hearing
/// `text`. Its CLI reads the box's settings as they are now, so no reopen waits for it.
fn start(meta: &Meta, folder: &str, url: String, text: Option<&str>) -> anyhow::Result<()> {
    let cfg = Cfg {
        agent: meta.agent.clone(),
        folder: folder.to_string(),
        name: meta.name.clone(),
        title: cli_name(meta).to_string(),
        session: meta.session.clone(),
        text: text.map(str::to_string),
        mcp: url,
    };
    let cfg = serde_json::to_string(&cfg)?;
    let _ = std::fs::remove_file(crate::listen::reopen_file(&meta.name));
    let out = in_box(
        &[
            "tmux",
            "-u",
            "new-session",
            "-d",
            "-s",
            &meta.name,
            "-x",
            "200",
            "-y",
            "50",
            "-c",
            folder,
            BOX_BIN,
            "box",
            "session",
            &cfg,
        ],
        None,
    );
    if !out.ok() {
        return Err(stop!(
            "Couldn't start {} in the box: {}",
            cli_name(meta),
            last_chars(out.stderr.trim(), 300)
        ));
    }
    // The bar under the terminal has Home's tabs: F1 or a click on the left goes back to Home.
    // Set here, so a box built before has them too.
    for (option, value) in status_bar(meta) {
        in_box(
            &["tmux", "set-option", "-t", &meta.name, option, &value],
            None,
        );
    }
    for key in ["F1", "MouseDown1StatusLeft"] {
        in_box(&["tmux", "bind-key", "-n", key, "detach-client"], None);
    }
    Ok(())
}

/// The bar under an agent's terminal, as tmux options: Home's tabs (OpenHerd · F1 Home · F2 its
/// CLI), with the agent's own lit, and which agent and project it is, where the window has room
/// for that beside the tabs. tmux reads `#` as a format: none is left in a name.
pub(super) fn status_bar(meta: &Meta) -> Vec<(&'static str, String)> {
    let name = meta.name.replace('#', "");
    let project = meta.project.replace('#', "");
    let tab = format!(" F2 {} ", cli_name(meta));
    let which = format!(" {name} in {project} ·").replace(',', "#,");
    let closing = " keeps working if you close this window ";
    let all = [" OpenHerd  F1 Home ", &tab, &which, closing];
    let room: usize = all.iter().map(|part| part.chars().count()).sum();
    vec![
        ("status-left-length", "40".into()),
        ("status-left", "#[bold] OpenHerd #[nobold] F1 Home ".into()),
        (
            "window-status-current-format",
            format!("#[bg=colour215,fg=colour233,bold]{tab}"),
        ),
        ("window-status-format", tab),
        ("status-right-length", "100".into()),
        (
            "status-right",
            format!("#{{?#{{e|>:#{{client_width}},{room}}},{which},}}{closing}"),
        ),
    ]
}
