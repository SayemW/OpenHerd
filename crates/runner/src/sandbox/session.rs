//! The agent's terminal, in the box (`openherd box session`): its CLI, and when the CLI quits
//! (a Ctrl-C, say), a line that starts it again, in the same conversation, on Enter or when
//! messages come. The CLI starts with the agent's own OpenHerd key (a placeholder) in
//! `OPENHERD_TOKEN`, where the MCP configs of Codex, Grok and `OpenCode` read it; Copilot gets
//! OpenHerd's MCP server with it each time it starts, and none of its own. Codex runs without its shared background
//! server, which keeps the environment, and so the key, of the first Codex that started it.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::tidy::grok_sessions;
use super::{first_line, new_model};
use crate::model::Model;
use crate::ui;

/// What the runner tells the agent's terminal.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Cfg {
    /// The agent's CLI (an id).
    pub(crate) agent: String,
    /// The agent's folder.
    pub(crate) folder: String,
    /// The agent's name.
    pub(crate) name: String,
    /// Its CLI's name, for the person.
    pub(crate) title: String,
    /// Its conversation's id (Claude Code's and Copilot's).
    #[serde(default)]
    pub(crate) session: String,
    /// The model it runs with, and how hard it thinks.
    #[serde(flatten)]
    pub(crate) model: Model,
    /// What it hears first, if anything.
    #[serde(default)]
    pub(crate) text: Option<String>,
    /// OpenHerd's MCP server, or empty while the agent has no key.
    #[serde(default)]
    pub(crate) mcp: String,
}

/// The agent's OpenHerd key, as its folder holds it: a placeholder, which works only through the
/// gate, or empty (never a real key).
pub(super) fn key(folder: &Path) -> String {
    let token = std::fs::read_to_string(folder.join(".openherd").join("token")).unwrap_or_default();
    let token = token.trim();
    if token.starts_with("herd_gate_") {
        token.to_string()
    } else {
        String::new()
    }
}

/// Copilot's flags that add OpenHerd's MCP server, with the agent's placeholder.
fn copilot_mcp(cfg: &Cfg) -> Vec<String> {
    let token = key(Path::new(&cfg.folder));
    if cfg.mcp.is_empty() || token.is_empty() {
        return Vec::new();
    }
    let server = json!({"type": "http", "url": cfg.mcp, "tools": ["*"],
                        "headers": {"Authorization": format!("Bearer {token}")}});
    let config = json!({"mcpServers": {"openherd": server}});
    vec!["--additional-mcp-config".into(), config.to_string()]
}

/// The files under `dir`, at any depth, whose names `keep` takes (hidden ones aside, as a glob
/// sees them).
pub(super) fn files_under(dir: &Path, keep: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            files_under(&entry.path(), keep, out);
        } else if keep(&name) {
            out.push(entry.path());
        }
    }
}

/// Codex's last conversation in the agent's folder, if it had one.
pub(super) fn codex_id(home: &Path, folder: &str) -> String {
    let mut found = Vec::new();
    let rollout = |n: &str| {
        n.starts_with("rollout-")
            && Path::new(n)
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jsonl"))
    };
    files_under(&home.join(".codex").join("sessions"), &rollout, &mut found);
    let changed = |f: &PathBuf| {
        std::fs::metadata(f)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    found.sort_by_key(changed);
    let mut best = String::new();
    for file in found {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let head: serde_json::Value =
            serde_json::from_str(text.lines().next().unwrap_or_default()).unwrap_or_default();
        let payload = &head["payload"];
        if payload["cwd"].as_str() == Some(folder)
            && let Some(id) = payload["id"].as_str().filter(|id| !id.is_empty())
        {
            best = id.to_string();
        }
    }
    best
}

/// Whether Claude Code has this conversation already.
fn claude_had(home: &Path, session: &str) -> bool {
    let Ok(projects) = std::fs::read_dir(home.join(".claude").join("projects")) else {
        return false;
    };
    projects
        .filter_map(Result::ok)
        .any(|p| p.path().join(format!("{session}.jsonl")).is_file())
}

/// Whether Grok Build has a conversation in the agent's folder. It keeps one from its start, which
/// it doesn't go on with before anything was said in it.
fn grok_had(home: &Path, folder: &str) -> bool {
    let sessions = home.join(".grok/sessions").join(grok_sessions(folder));
    let Ok(sessions) = std::fs::read_dir(sessions) else {
        return false;
    };
    sessions.filter_map(Result::ok).any(|session| {
        std::fs::read(session.path().join("summary.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            .is_some_and(|summary| summary["num_messages"].as_u64() > Some(0))
    })
}

/// The file that says the agent's CLI ran in its folder, so it goes on with its last
/// conversation there.
pub(super) fn started(folder: &Path) -> PathBuf {
    folder.join(".openherd").join("started")
}

/// A command, word by word.
#[derive(Debug, Default)]
struct Words(Vec<String>);

impl Words {
    /// These words, after the ones before.
    fn add<S: AsRef<str>>(mut self, words: &[S]) -> Self {
        self.0.extend(words.iter().map(|w| w.as_ref().to_string()));
        self
    }

    /// These words, if `yes`.
    fn when(self, yes: bool, words: &[&str]) -> Self {
        if yes { self.add(words) } else { self }
    }

    /// `flag` and `text`, if there's a text.
    fn text(self, flag: &str, text: Option<&str>) -> Self {
        match text {
            Some(t) => self.add(&[flag, t]),
            None => self,
        }
    }
}

/// How Codex runs here: with its own server, in this terminal, since the shared one runs every
/// Codex's tools with the environment of the first. Near its usage limit it goes on, with no
/// question about a cheaper model: that would hold up an agent nobody watches, even once its usage
/// is back.
const CODEX: [&str; 4] = [
    "--dangerously-bypass-approvals-and-sandbox",
    "--no-daemon",
    "-c",
    "notice.hide_rate_limit_model_nudge=true",
];

/// The command that starts the agent's CLI with its model, in its conversation if it had one,
/// hearing `text`.
pub(super) fn command(cfg: &Cfg, home: &Path, text: Option<&str>) -> Vec<String> {
    let more: Vec<&str> = text.into_iter().collect();
    let model = cfg.model.options(&cfg.agent);
    // These resume the last conversation in this folder, once there is one.
    let again = started(Path::new(&cfg.folder)).exists();
    let words = match cfg.agent.as_str() {
        "claude" => {
            let had = claude_had(home, &cfg.session);
            let resume = if had { "--resume" } else { "--session-id" };
            Words::default()
                .add(&["claude", "--dangerously-skip-permissions"])
                .add(&model)
                .add(&[resume, &cfg.session])
                .add(&more)
        }
        "codex" => {
            let sid = codex_id(home, &cfg.folder);
            Words::default()
                .add(&["codex"])
                .when(!sid.is_empty(), &["resume"])
                .add(&CODEX)
                .add(&model)
                .when(!sid.is_empty(), &[&sid])
                .add(&more)
        }
        "antigravity" => Words::default()
            .add(&["agy", "--dangerously-skip-permissions"])
            .add(&model)
            .when(again, &["-c"])
            .text("-i", text),
        "grok" => Words::default()
            .add(&["grok", "--always-approve"])
            .add(&model)
            .when(grok_had(home, &cfg.folder), &["-c"])
            .add(&more),
        "copilot" => Words::default()
            .add(&["copilot", "--allow-all", "--no-auto-update"])
            // Its own MCP servers (GitHub's) work on the person's account through Copilot's
            // service, which the gate keeps out: on, they'd only show as failed.
            .add(&["--disable-builtin-mcps"])
            .add(&copilot_mcp(cfg))
            .add(&model)
            // Its own conversation: `--continue` takes the last one of any agent in the same
            // repository.
            .add(&[format!("--session-id={}", cfg.session)])
            .text("-i", text),
        _ => Words::default()
            .add(&["opencode", "--auto"])
            .add(&model)
            .when(again, &["--continue"])
            .text("--prompt", text.filter(|_| !again)),
    };
    words.0
}

/// Whether the CLI drops a line it's started with, so the terminal types it instead
/// ([`first_line`]).
pub(super) fn drops_line(cfg: &Cfg) -> bool {
    cfg.agent == "opencode" && started(Path::new(&cfg.folder)).exists()
}

/// How long the CLI runs before its folder counts as having its conversation: one that fails at
/// once never does.
const RAN: Duration = Duration::from_secs(30);

/// Runs the CLI until it quits, and says how it ended, marking its folder `started` once it has run for `ran`: from then
/// on it starts in its last conversation, even after its terminal stops under it (as a reopen or
/// a restart of the box stops it).
pub(super) fn run_cli(
    cli: &mut Command,
    marker: &Path,
    ran: Duration,
) -> std::io::Result<ExitStatus> {
    let mut child = cli.spawn()?;
    let began = Instant::now();
    while began.elapsed() < ran {
        if let Some(ended) = child.try_wait()? {
            return Ok(ended);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(marker);
    child.wait()
}

/// Whether a CLI that `ended` like this after `took` failed at once. One that quits well that soon
/// was told to.
pub(super) fn at_once(ended: &std::io::Result<ExitStatus>, took: Duration) -> bool {
    took < Duration::from_secs(5) && !ended.as_ref().is_ok_and(ExitStatus::success)
}

/// Runs the agent's CLI, hearing `text`, until it quits: whether it failed at once.
fn run_once(cfg: &Cfg, home: &Path, text: Option<&str>) -> bool {
    new_model::give(cfg);
    let folder = Path::new(&cfg.folder);
    let cmd = command(cfg, home, text);
    let Some((program, args)) = cmd.split_first() else {
        return false;
    };
    let mut cli = Command::new(program);
    cli.args(args)
        .env("OPENHERD_TOKEN", key(folder))
        .envs(super::plugs::variables(home));
    let line = text.filter(|_| drops_line(cfg));
    let quit = AtomicBool::new(false);
    let began = Instant::now();
    let ran = std::thread::scope(|all| {
        if let Some(line) = line {
            all.spawn(|| first_line::type_when_ready(line, &quit));
        }
        let ran = run_cli(&mut cli, &started(folder), RAN);
        quit.store(true, Ordering::Relaxed);
        ran
    });
    if let Err(e) = &ran {
        ui::say(&format!("{} couldn't start: {e}", cfg.title));
    }
    let failed = at_once(&ran, began.elapsed());
    if failed {
        std::thread::sleep(Duration::from_secs(3)); // don't spin
    }
    failed
}

/// Runs the agent's terminal until the box stops.
pub(super) fn run(cfg: &str) -> anyhow::Result<()> {
    let cfg: Cfg = serde_json::from_str(cfg)?;
    ignore_ctrl_c();
    let home = crate::paths::home();
    let mut text = cfg.text.clone();
    loop {
        // After a restart of the box its agents start together, and one may find a file in their
        // home that another holds, as OpenCode's database: it's started a second time.
        if run_once(&cfg, &home, text.as_deref()) {
            run_once(&cfg, &home, text.as_deref());
        }
        ui::say(&format!(
            "\n{} stopped. Press Enter to start it again, or type a message for it first.",
            cfg.title
        ));
        ui::say(&format!(
            "When messages come for {}, it starts again. F1 goes back to Home.",
            cfg.name
        ));
        text = ask();
    }
}

/// What the person types at the `> ` prompt: a message, or None for Enter alone.
fn ask() -> Option<String> {
    let stdin = std::io::stdin();
    loop {
        print!("> ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(n) if n > 0 => {
                let line = line.trim();
                return (!line.is_empty()).then(|| line.to_string());
            }
            // Nothing to read (no terminal attached): wait, and ask again.
            _ => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// Ctrl-C is the CLI's, not the terminal's: this keeps running, and starts the CLI again. The
/// CLI itself hears it as usual, since a program that starts has no handler of ours.
fn ignore_ctrl_c() {
    #[cfg(unix)]
    {
        let heard = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, heard);
    }
}
