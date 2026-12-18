//! Each agent's terminal in the box, run as the agent's own user (`users`): its folder's OpenHerd
//! key (a placeholder), its sign-ins (placeholders too), OpenHerd's MCP server added to its CLI,
//! and its CLI started in tmux, with Home's tabs on the bar.

use crate::agents::{Meta, cli_name, is_placeholder, try_meta};
use crate::fail::stop;
use crate::run::{MCP, WORK, as_agent, as_agent_input, last_chars};

use super::BOX_BIN;
use super::session::Cfg;
use super::users::ensure_user;

/// The commands, run in the agent's folder before its CLI starts, that add OpenHerd's MCP server
/// (at `url`) to that CLI. None holds the agent's key: each CLI reads it from `OPENHERD_TOKEN`,
/// which the agent's terminal sets to its own (`session`), where no other agent can read it
/// (another user's command line is open to all in the box; its environment isn't). Claude Code
/// keeps the server per folder, Codex and Grok in the agent's own config; `OpenCode` and
/// Antigravity get it from `seed` (Antigravity, which expands no variables, with the key in a file
/// of the agent's own), and Copilot each time it starts (`session`).
pub(super) fn mcp_commands(agent: &str, url: &str) -> Vec<Vec<String>> {
    if url.is_empty() {
        return Vec::new();
    }
    let header = "Authorization: Bearer ${OPENHERD_TOKEN}";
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
                header,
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
            header,
            MCP,
            url,
        ]],
        _ => Vec::new(),
    };
    cmds.into_iter()
        .map(|c| c.into_iter().map(String::from).collect())
        .collect()
}

/// What the agent's folder holds as its OpenHerd key: a placeholder, or empty for none.
pub(crate) fn folder_token(meta: &Meta) -> String {
    let file = format!("{WORK}/{}/.openherd/token", meta.name);
    let out = as_agent(&meta.name, &["cat", &file], None);
    if out.ok() {
        out.stdout.trim().to_string()
    } else {
        String::new()
    }
}

/// Writes the placeholder in the agent's folder, readable by the agent alone. It goes through
/// the command's input: a command's words are open to every user in the box.
fn write_token(name: &str, placeholder: &str) -> bool {
    let folder = format!("{WORK}/{name}/.openherd");
    let script = r#"mkdir -p "$1" && umask 077 && echo "*" > "$1/.gitignore" && cat > "$1/token""#;
    let text = format!("{placeholder}\n");
    as_agent_input(
        name,
        &["sh", "-c", script, "sh", &folder],
        None,
        Some(&text),
    )
    .ok()
}

/// Gives the agent's folder its OpenHerd key's placeholder, which works only through the gate,
/// where the real key is kept. Its record here keeps the placeholder too (`meta.key`; see
/// `agents::agent_key`), and its folder gets it from there each time it starts.
// A box that couldn't take it doesn't stop the start: the record keeps the placeholder, and the
// key it stands for is kept at the gate already (a start code works once).
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn put_token(meta: &mut Meta, placeholder: &str) -> anyhow::Result<()> {
    meta.key = Some(placeholder.to_string());
    write_token(&meta.name, placeholder);
    Ok(())
}

/// Readies the agent's folder before its CLI starts: its record's placeholder in it (which the
/// agent can't change), the box's settings for its CLI, and OpenHerd's MCP server added (see
/// [`mcp_commands`]). The server's address, or empty while the agent has no placeholder.
fn ready_folder(meta: &Meta, folder: &str) -> String {
    let name = &meta.name;
    if let Some(key) = meta.key.as_deref().filter(|k| is_placeholder(k))
        && folder_token(meta) != key
    {
        write_token(name, key);
    }
    // Never a real key in a config.
    let url = if is_placeholder(&folder_token(meta)) {
        format!("{}/mcp", meta.site)
    } else {
        String::new()
    };
    as_agent(
        name,
        &[BOX_BIN, "box", "seed", &meta.agent, folder, &url],
        None,
    );
    for cmd in mcp_commands(&meta.agent, &url) {
        let words: Vec<&str> = cmd.iter().map(String::as_str).collect();
        as_agent(name, &words, Some(folder));
    }
    url
}

/// Starts the agent's terminal in the box, as its own user: its CLI, in its own folder, in tmux,
/// so a window on this computer can show it, with OpenHerd's MCP server added. A new agent starts
/// a new conversation with `text`; one that had a conversation goes on with it, hearing `text` if
/// given.
pub(crate) fn launch(meta: &Meta, text: Option<&str>) -> anyhow::Result<()> {
    let uid = ensure_user(meta)?;
    // Its record as its user's setup left it: a moved agent's key has a new placeholder.
    let meta = try_meta(&meta.name).unwrap_or_else(|| meta.clone());
    let name = meta.name.as_str();
    super::up::put_sign_ins(name, uid)?;
    let folder = format!("{WORK}/{name}");
    let url = ready_folder(&meta, &folder);
    let cfg = Cfg {
        agent: meta.agent.clone(),
        folder: folder.clone(),
        name: meta.name.clone(),
        title: cli_name(&meta).to_string(),
        session: meta.session.clone(),
        text: text.map(str::to_string),
        mcp: url,
    };
    let cfg = serde_json::to_string(&cfg)?;
    let out = as_agent(
        name,
        &[
            "tmux",
            "-u",
            "new-session",
            "-d",
            "-s",
            name,
            "-x",
            "200",
            "-y",
            "50",
            "-c",
            &folder,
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
            cli_name(&meta),
            last_chars(out.stderr.trim(), 300)
        ));
    }
    // The bar under the terminal has Home's tabs: F1 or a click on the left goes back to Home.
    // Set here, so a box built before has them too.
    for (option, value) in status_bar(&meta) {
        as_agent(
            name,
            &["tmux", "set-option", "-t", name, option, &value],
            None,
        );
    }
    for key in ["F1", "MouseDown1StatusLeft"] {
        as_agent(
            name,
            &["tmux", "bind-key", "-n", key, "detach-client"],
            None,
        );
    }
    Ok(())
}

/// The bar under an agent's terminal, as tmux options: Home's tabs (OpenHerd · F1 Home · F2 its
/// CLI), with the agent's own lit, and which agent and project it is. tmux reads `#` as a
/// format: none is left in a name.
pub(super) fn status_bar(meta: &Meta) -> Vec<(&'static str, String)> {
    let name = meta.name.replace('#', "");
    let project = meta.project.replace('#', "");
    let cli = cli_name(meta);
    vec![
        ("status-left-length", "40".into()),
        ("status-left", "#[bold] OpenHerd #[nobold] F1 Home ".into()),
        (
            "window-status-current-format",
            format!("#[bg=colour215,fg=colour233,bold] F2 {cli} "),
        ),
        ("window-status-format", format!(" F2 {cli} ")),
        ("status-right-length", "100".into()),
        (
            "status-right",
            format!(" {name} in {project} · closing this window stops it "),
        ),
    ]
}
