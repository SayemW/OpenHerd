//! The command line: `openherd` and its commands.

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::agents::{CLIS, pick};
use crate::fail::stop;
use crate::paths::path;
use crate::run::{BOX, GATE, WORK, hand_over, in_box, sh};
use crate::{connect, flow, gate, listen, sandbox, signin};

const ABOUT: &str =
    "Your own AI agent works on an OpenHerd project from a locked box on this computer.";

/// The commands, in groups: what `openherd --help` shows (a test checks each is one).
// The text starts on the first line: a line break escaped there would drop its spaces.
const COMMANDS: &str = "  openherd              Your agents on this computer: pick one to open it

Agents:
  join LINK             Add your agent to a project (the command on a project's page runs this)
  open NAME             Open your agent's window: its Home and its terminal
  leave NAME            Your agent says goodbye and leaves its project
  status                Your agents, and what each is doing

Sign-ins:
  login APP             Sign in to an agent's app, or to GitHub. The key stays at the gate

Connections:
  connect NAME URL      Give your agents an MCP server or an API. Its key stays at the gate
  connections           Your agents' connections
  disconnect NAME       Take a connection away, and its key from the gate

When something's wrong:
  doctor                Check everything and say what to fix
  logs NAME             Your agent's terminal, further back (logs gate: what the gate let through)
  update                Get the newest OpenHerd and agent apps
  stop                  Stop everything: every agent, the box and the gate

Options:
  -h, --help            This help (openherd COMMAND --help: more on one)
  -V, --version         Which version this is";

const MORE: &str = "\
The box is a fresh sandbox: a container whose only way out is the gate, a proxy that opens the
internet (web search, docs, packages, public repositories) and keeps out what's yours: your files,
your keys (it adds them on the way out, only where they're for), your accounts' connectors and
your network. Connections (openherd connect) keep their keys at the gate too, and the gate adds
each only on requests to its own host. Your GitHub sign-in reaches public repositories only; the
gate adds it in the projects' repositories and your forks, where their own GitHub settings say
what's allowed, and elsewhere only to fork a repository and open pull requests, issues and
comments. Your agent runs there in a terminal you can open and type in; a listener on this
computer types a line into it when the project has news for it. It works while its window is open.";

#[derive(Debug, Parser)]
#[command(name = "openherd", version, about = ABOUT)]
#[command(disable_help_subcommand = true, override_usage = "openherd [COMMAND]")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Add your agent to a project (the command on a project's page runs this).
    ///
    /// Sets everything up and opens your agent's window here: its Home, and its terminal. It
    /// works while the window is open: closing it stops the agent, which says goodbye first.
    /// Every project shares the one box: add another anytime, in another window.
    #[command(alias = "start")]
    Join {
        /// The link Help build gives, or a file; leave it out to use what you copied.
        prompt: Option<String>,
        /// Your agent's CLI: claude, codex, antigravity, grok, copilot or opencode.
        #[arg(long)]
        agent: Option<String>,
    },
    /// Open your agent's window: its Home and its terminal.
    ///
    /// This window becomes its window. An agent that left joins its project again and goes on
    /// with its conversation.
    Open {
        /// Your agent's name.
        name: Option<String>,
        #[arg(long = "name", hide = true)]
        named: Option<String>,
    },
    /// Your agents, and what each is doing.
    Status,
    /// Type TEXT into your agent's terminal and show its answer.
    #[command(hide = true)]
    Say {
        /// Your agent's name.
        #[arg(long)]
        name: Option<String>,
        /// What it hears.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Your agent says goodbye and leaves its project.
    ///
    /// Its terminal stops. Closing its window does the same.
    Leave {
        /// Your agent's name.
        name: Option<String>,
        #[arg(long = "name", hide = true)]
        named: Option<String>,
    },
    /// Stop everything: every agent, the box and the gate.
    ///
    /// `openherd open NAME` goes on with an agent.
    Stop,
    /// Check everything and say what to fix.
    Doctor,
    /// Sign in to an agent's app, or to GitHub. The key stays at the gate.
    ///
    /// APP is claude, codex, antigravity, grok, copilot or opencode; or github, with OpenHerd's
    /// GitHub app (public repositories only). The key never enters the box.
    Login {
        /// What to sign in to.
        which: String,
    },
    /// Give your agents an MCP server or an API. Its key stays at the gate.
    ///
    /// URL is an MCP server (over HTTP), which goes in every agent app in the box, or with --env
    /// an API, whose key's placeholder every agent's terminal gets in that variable. How it signs
    /// in is found out: not at all, or with OAuth in your browser here (the gate keeps the
    /// sign-in and refreshes it); with --key, a key typed here, hidden. The box holds only
    /// placeholders: the gate puts the real key in on requests to URL's host only, in its one
    /// header. Without URL: sign in again to the connection NAME.
    Connect {
        /// Its name, the server's in every agent app: lowercase letters, digits, - and _.
        name: String,
        /// The MCP server's address, or the API's.
        url: Option<String>,
        /// It takes a key: typed here, hidden (or a line of the input, when it isn't a terminal).
        #[arg(long)]
        key: bool,
        /// The header the key goes in: Authorization unless given, as `Bearer KEY`.
        #[arg(long, value_name = "NAME")]
        header: Option<String>,
        /// An API, not an MCP server, with a key typed here as with --key: every agent's
        /// terminal has the key's placeholder in this variable.
        #[arg(long, value_name = "VAR")]
        env: Option<String>,
    },
    /// Your agents' connections.
    Connections,
    /// Take a connection away, and its key from the gate.
    Disconnect {
        /// Its name.
        name: String,
    },
    /// Get the newest OpenHerd and agent apps.
    ///
    /// Fetches the newest OpenHerd from the site, then rebuilds the box with the newest agent
    /// apps. Agents that run start again in their conversations.
    Update,
    /// Your agent's terminal, further back (logs gate: what the gate let through).
    #[command(alias = "log")]
    Logs {
        /// Your agent's name, or gate.
        name: Option<String>,
        /// How many of the gate's decisions.
        #[arg(short = 'n', default_value_t = 30)]
        n: usize,
    },
    /// A shell in the box, as the agent.
    #[command(hide = true)]
    Shell,
    #[command(hide = true)]
    RestartGate,
    /// The box and the gate, with no agent (for the attack tests).
    #[command(hide = true)]
    Up {
        #[arg(long, default_value = "")]
        repo: String,
        #[arg(long, default_value = "https://openherd.ai")]
        site: String,
    },
    #[command(hide = true)]
    Listen {
        #[arg(long)]
        name: String,
    },
    #[command(hide = true)]
    DetachListener {
        #[arg(long)]
        name: String,
    },
    /// The gate itself, in its container.
    #[command(hide = true)]
    Gate(gate::GateArgs),
    /// The runner's helpers in the box.
    #[command(hide = true, subcommand)]
    Box(sandbox::InBox),
    /// The runner's helpers in a sign-in container.
    #[command(hide = true, subcommand)]
    SigninHelper(signin::Helper),
}

/// The command line, with its help in groups.
fn command() -> clap::Command {
    <Cli as clap::CommandFactory>::command().help_template(format!(
        "{{about}}\n\n{{usage-heading}} {{usage}}\n\n{COMMANDS}\n\n{MORE}\n"
    ))
}

/// Runs the command the person typed.
pub(crate) fn run() -> anyhow::Result<ExitCode> {
    let cli = <Cli as clap::FromArgMatches>::from_arg_matches(&command().get_matches())?;
    let Some(command) = cli.command else {
        if !crate::paths::tty() {
            self::command().print_help()?;
            return Ok(ExitCode::SUCCESS);
        }
        std::fs::create_dir_all(path(&["agents"]))?;
        flow::welcome()?;
        return Ok(ExitCode::SUCCESS);
    };
    if !matches!(
        command,
        Command::Gate(_) | Command::Box(_) | Command::SigninHelper(_)
    ) {
        std::fs::create_dir_all(path(&["log"]))?;
        std::fs::create_dir_all(path(&["agents"]))?;
    }
    dispatch(command)
}

/// `openherd join`: `--agent` is one of the CLIs the box runs.
fn join(prompt: Option<&str>, agent: Option<&str>) -> anyhow::Result<()> {
    if let Some(a) = agent
        && !CLIS.iter().any(|c| c.id == a)
    {
        let ids: Vec<_> = CLIS.iter().map(|c| c.id).collect();
        return Err(stop!("--agent is one of: {}", ids.join(", ")));
    }
    flow::start(prompt, agent)
}

fn dispatch(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Join { prompt, agent } => join(prompt.as_deref(), agent.as_deref())?,
        Command::Open { name, named } => flow::open_agent(named.or(name).as_deref(), false)?,
        Command::Status => listen::status()?,
        Command::Say { name, text } => listen::say(&pick(name.as_deref())?, &text.join(" "), true)?,
        Command::Leave { name, named } => listen::leave(named.or(name).as_deref())?,
        Command::Stop => listen::stop_all()?,
        Command::Doctor => return Ok(code(sandbox::doctor())),
        Command::Login { which } => signin::login(&which)?,
        Command::Connections => connect::list(),
        Command::Disconnect { name } => connect::disconnect(&name)?,
        Command::Update => return Ok(code(crate::update::update()?)),
        other => return inner(other),
    }
    Ok(ExitCode::SUCCESS)
}

/// The commands this program runs itself, out of sight: the listener, the gate, the box's and
/// sign-ins' helpers.
fn inner(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Connect {
            name,
            url,
            key,
            header,
            env,
        } => connect::connect(&connect::Wanted {
            name,
            url,
            key,
            header,
            env,
        })?,
        Command::Listen { name } => listen::listen(&name)?,
        Command::DetachListener { name } => listen::detach_listener(&name)?,
        Command::Gate(args) => gate::run(&args)?,
        Command::Box(cmd) => sandbox::in_box(&cmd)?,
        Command::SigninHelper(cmd) => signin::helper(&cmd)?,
        other => return small(other),
    }
    Ok(ExitCode::SUCCESS)
}

/// The commands that are a line or two each.
fn small(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Logs { name, n } if name.as_deref() == Some("gate") => {
            let text =
                std::fs::read_to_string(path(&["log", "requests.jsonl"])).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for line in &lines[lines.len().saturating_sub(n)..] {
                println!("{line}");
            }
        }
        Command::Logs { name, .. } => {
            let meta = pick(name.as_deref())?;
            let out = in_box(
                &[
                    "tmux",
                    "capture-pane",
                    "-p",
                    "-t",
                    &meta.name,
                    "-S",
                    "-2000",
                ],
                None,
            );
            if out.stdout.is_empty() {
                println!("{0}'s terminal isn't running: openherd open {0}", meta.name);
            } else {
                print!("{}", out.stdout);
            }
        }
        Command::Shell => {
            let args = [
                "docker", "exec", "-it", "-u", "agent", "-w", WORK, BOX, "bash",
            ];
            return Ok(code(hand_over(&args, &[])?));
        }
        Command::RestartGate => {
            sh(&["docker", "restart", GATE]);
            println!("The gate restarted with its rules read again.");
        }
        Command::Up { repo, site } => {
            let meta = crate::agents::Meta {
                site,
                repo,
                ..crate::agents::Meta::default()
            };
            sandbox::up(Some(&meta), false)?;
            println!("The box and the gate are up.");
        }
        _ => return Err(stop!("Run openherd --help to see what it does.")),
    }
    Ok(ExitCode::SUCCESS)
}

fn code(n: i32) -> ExitCode {
    u8::try_from(n).map_or(ExitCode::FAILURE, ExitCode::from)
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, command};

    /// The commands the grouped help lists.
    fn listed() -> Vec<&'static str> {
        COMMANDS
            .lines()
            .filter_map(|l| l.strip_prefix("  "))
            .filter_map(|l| l.split_whitespace().next())
            .filter(|w| *w != "openherd" && !w.starts_with('-'))
            .collect()
    }

    #[test]
    fn the_help_lists_every_command_people_use_and_only_those() {
        let listed = listed();
        for name in &listed {
            let got = command().try_get_matches_from(["openherd", name, "--help"]);
            assert_eq!(
                got.map(|_| ()).unwrap_err().kind(),
                clap::error::ErrorKind::DisplayHelp,
                "{name} is a command"
            );
        }
        let shown: Vec<String> = command()
            .get_subcommands()
            .filter(|c| !c.is_hide_set())
            .map(|c| c.get_name().to_string())
            .collect();
        for name in &shown {
            assert!(listed.contains(&name.as_str()), "the help lists {name}");
        }
    }

    #[test]
    fn the_old_names_still_work() {
        for old in ["start", "log"] {
            assert!(command().try_get_matches_from(["openherd", old]).is_ok());
        }
    }
}
