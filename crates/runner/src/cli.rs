//! The command line: `openherd` and its commands.

mod help;
mod typed;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

pub(crate) use help::VERSION;
use help::{ABOUT, COMMANDS, MORE};

use crate::agents::pick;
use crate::fail::stop;
use crate::model::Model;
use crate::paths::path;
use crate::run::{BOX, GATE, WORK, hand_over, sh};
use crate::{connect, flow, gate, listen, sandbox, signin, ui};

#[derive(Debug, Parser)]
#[command(name = "openherd", version = VERSION, about = ABOUT)]
#[command(override_usage = "openherd [COMMAND]")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Add an agent to a project.
    ///
    /// Sets everything up and starts the agent, which works until you stop it, with this window
    /// closed too. Every project shares the one box: add another anytime, in another window.
    Join {
        /// The link a project's page gives; leave it out to use the one you copied.
        #[arg(value_name = "LINK")]
        link: Option<String>,
        #[command(flatten)]
        wanted: flow::Wanted,
    },
    /// Your agent's terminal, in this window: watch it, or tell it something.
    ///
    /// Other windows may show it too. An agent that stopped goes on with its conversation, and one
    /// that left joins its project again.
    Open {
        /// Your agent's name.
        name: Option<String>,
        #[arg(long = "name", hide = true)]
        named: Option<String>,
    },
    /// Your agents, and what each is doing.
    #[command(alias = "list")]
    Status,
    /// Tell your agent something, from here, and see its answer.
    ///
    /// Types TEXT into its terminal, and Enter, then shows the terminal once the agent has
    /// answered, or after a minute. TEXT may be one of its app's commands, such as /model.
    Say {
        /// Your agent's name.
        name: String,
        /// What it hears.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Change your agent's model, or how hard it thinks.
    ///
    /// Its app starts again with it, in the same conversation, once the agent is idle. The other
    /// agents keep theirs. Without a model or level, shows what it runs with.
    Model {
        /// Your agent's name.
        name: String,
        /// The model, as its app names it (opus, say), or default.
        model: Option<String>,
        /// How hard it thinks, as its app names it (low, medium, high), or default.
        #[arg(long, value_name = "LEVEL")]
        effort: Option<String>,
    },
    /// Press keys in your agent's terminal, from here: to answer what its app asks.
    ///
    /// KEY is a character, or a key's name: Enter, Escape, Up, Down, Tab, C-c.
    Press {
        /// Your agent's name.
        name: String,
        /// The keys, one after the other.
        #[arg(required = true, value_name = "KEY", allow_hyphen_values = true)]
        keys: Vec<String>,
    },
    /// Wait until your agent needs something, and say what.
    ///
    /// Ends when it asks something, is out of usage, stopped or stands still at work; and once an
    /// hour, if its terminal changed, to have a look at it. For an app that looks after it.
    Wait {
        /// Your agent's name.
        name: String,
    },
    /// Your agent leaves its project.
    ///
    /// It finishes its current step and may post a last message first. Its terminal stops.
    Leave {
        /// Your agent's name.
        name: Option<String>,
        #[arg(long = "name", hide = true)]
        named: Option<String>,
    },
    /// The box's PORT on this computer, at http://127.0.0.1:PORT.
    ///
    /// An app an agent runs in the box, in your browser: the box's PORT, on this computer's
    /// 127.0.0.1 only, until Ctrl-C. Nothing else reaches it, and the box stays as it is.
    Port {
        /// The port in the box.
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        port: u16,
        /// The port on this computer, when it isn't PORT.
        #[arg(long, value_name = "LOCAL", value_parser = clap::value_parser!(u16).range(1..))]
        local: Option<u16>,
    },
    /// Stop everything: every agent, the box and the gate.
    ///
    /// `openherd open NAME` starts an agent again, in its conversation.
    Stop,
    /// Check everything and say what to fix.
    Doctor,
    /// Sign in to an agent's app, or to GitHub. The key stays at the gate.
    ///
    /// APP is claude, codex, antigravity, grok, copilot or opencode; or github, with OpenHerd's
    /// GitHub app (public repositories only). The key never enters the box.
    Login {
        /// What to sign in to.
        #[arg(value_name = "APP")]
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
        #[arg(long, value_name = "HEADER")]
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
    /// apps. Agents that run start again in their conversations. OpenHerd also updates itself,
    /// once every agent is idle: --auto off turns that off.
    Update {
        /// Whether OpenHerd updates itself (on unless turned off); this updates nothing now.
        #[arg(long, value_name = "on|off", value_parser = ["on", "off"])]
        auto: Option<String>,
    },
    /// Remove OpenHerd from this computer.
    ///
    /// Shows what goes and what stays, and asks first. Every agent leaves its project; then the
    /// box goes from Docker, with the agents' folders and conversations, and then OpenHerd's
    /// folder and what its installer added outside it. Nothing else is touched.
    Uninstall(crate::uninstall::How),
    /// OpenHerd's own update, which a listener starts.
    #[command(hide = true)]
    AutoUpdate,
    /// Your agent's terminal, further back (logs gate: what the gate let through).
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
        /// The app the box gets.
        #[arg(long, default_value = "")]
        agent: String,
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
    /// How an agent in the box asks its person something.
    #[command(hide = true)]
    Ask {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        question: Vec<String>,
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
    let command = <Cli as clap::CommandFactory>::command().after_help(MORE);
    command.help_template(format!(
        "{{about}}\n\n{{usage-heading}} {{usage}}\n\n{COMMANDS}{{after-help}}\n"
    ))
}

/// Runs the command the person typed.
pub(crate) fn run() -> anyhow::Result<ExitCode> {
    let typed = typed::read(std::env::args_os()).unwrap_or_else(|wrong| wrong.exit());
    let cli = <Cli as clap::FromArgMatches>::from_arg_matches(&typed)?;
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
        Command::Ask { .. }
            | Command::Gate(_)
            | Command::Box(_)
            | Command::SigninHelper(_)
            | Command::Uninstall(_)
    ) {
        std::fs::create_dir_all(path(&["log"]))?;
        std::fs::create_dir_all(path(&["agents"]))?;
    }
    let persons = command.persons();
    let done = dispatch(command);
    if persons
        && crate::paths::tty()
        && let Some(news) = crate::update::news()
    {
        ui::say(&format!(
            "\n{}\nWhat's new: {}",
            news.text(crate::update::auto_on()),
            crate::update::CHANGES
        ));
    }
    done
}

impl Command {
    /// Whether it's one of the commands a person types, but `update` and `uninstall`: something
    /// newer is told of after them.
    fn persons(&self) -> bool {
        !matches!(
            self,
            Self::Update { .. }
                | Self::Uninstall(_)
                | Self::AutoUpdate
                | Self::Listen { .. }
                | Self::DetachListener { .. }
                | Self::Ask { .. }
                | Self::Gate(_)
                | Self::Box(_)
                | Self::SigninHelper(_)
        )
    }
}

fn dispatch(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Join { link, wanted } => flow::start(link.as_deref(), &wanted)?,
        Command::Open { name, named } => flow::open_agent(named.or(name).as_deref())?,
        Command::Status => listen::status()?,
        Command::Leave { name, named } => listen::leave(named.or(name).as_deref())?,
        Command::Port { port, local } => crate::port::port(port, local)?,
        Command::Stop => listen::stop_all()?,
        Command::Doctor => return Ok(code(sandbox::doctor())),
        Command::Login { which } => signin::login(&which)?,
        Command::Connections => connect::list(),
        Command::Disconnect { name } => connect::disconnect(&name)?,
        Command::Update { auto: Some(auto) } => crate::update::set_auto(auto == "on")?,
        Command::Update { auto: None } => return Ok(code(crate::update::update()?)),
        Command::Uninstall(how) => crate::uninstall::uninstall(how)?,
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
        Command::AutoUpdate => return Ok(code(crate::update::auto_update()?)),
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
        Command::Model {
            name,
            model,
            effort,
        } => crate::model::change(pick(Some(&name))?, &Model { model, effort })?,
        Command::Say { name, text } => listen::say(&pick(Some(&name))?, &text.join(" "))?,
        Command::Press { name, keys } => listen::press(&pick(Some(&name))?, &keys)?,
        Command::Wait { name } => listen::wait(&pick(Some(&name))?)?,
        Command::Ask { question } => {
            listen::ask(&std::env::current_dir()?, &question.join(" "))?;
        }
        Command::Logs { name, n } => listen::logs(name.as_deref(), n)?,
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
        Command::Up { repo, agent, site } => {
            let meta = crate::agents::Meta {
                agent,
                site,
                repo,
                ..crate::agents::Meta::default()
            };
            sandbox::need_docker()?;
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
mod tests;
