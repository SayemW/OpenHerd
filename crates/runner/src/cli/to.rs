//! What runs each command.

use std::process::ExitCode;

use super::Command;
use crate::agents::pick;
use crate::fail::stop;
use crate::model::Model;
use crate::run::{BOX, GATE, WORK, hand_over, sh};
use crate::{connect, flow, gate, listen, sandbox, signin, smol};

/// Runs `command`.
pub(super) fn dispatch(command: Command) -> anyhow::Result<ExitCode> {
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
        Command::Switch { to } => smol::switch(to)?,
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
        Command::AutoUpdate => crate::update::auto_update(),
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
        Command::Shell { words } => {
            let how = if words.is_empty() { "-it" } else { "-i" };
            let mut args = vec!["docker", "exec", how, "-u", "agent", "-w", WORK, BOX];
            args.extend(words.iter().map(String::as_str));
            if words.is_empty() {
                args.push("bash");
            }
            return Ok(code(hand_over(&args, &[])?));
        }
        Command::RestartGate => {
            if smol::on() {
                smol::start_gate()?;
            } else {
                sh(&["docker", "restart", GATE]);
            }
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
            let _one = sandbox::hold()?;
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
