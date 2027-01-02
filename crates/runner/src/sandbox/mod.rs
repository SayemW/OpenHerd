//! The box and the gate: Docker, the box's image (built from `runner/agent/`, built into this
//! binary), the gate's rules (`state/policy.json`), starting and stopping both, and each agent's
//! terminal in the box (its CLI in tmux, with OpenHerd's MCP server added before it starts).
//!
//! The box's image holds this program, for Linux, as `/usr/local/bin/openherd`: the gate
//! runs from it (`openherd gate`), and so do the box's helpers (`openherd box …`, which
//! [`InBox`] lists).

mod apps;
mod containers;
mod disk;
mod docker;
mod doctor;
mod env;
mod first_line;
mod gpu;
mod image;
mod launch;
mod limits;
mod new_model;
mod parts;
mod plugs;
mod policy;
mod room;
#[cfg(unix)]
mod screen;
mod seed;
mod session;
mod setup;
mod tidy;
mod up;

#[cfg(test)]
mod tests;

// What the rest of the runner calls.
pub(crate) use containers::make_volumes;
pub(crate) use disk::{LABEL, human, prune};
pub(crate) use docker::{
    docker_problem, installed, may_use_docker, need_docker, rest_docker, running, starter_path,
};
pub(crate) use doctor::doctor;
pub(crate) use env::box_env;
#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
pub(crate) use image::hash_of; // for smolvm's tests
#[cfg(test)]
pub(crate) use image::with_box_binary;
pub(crate) use image::{
    INSTALL, box_binary, build, built_from_these, current_helpers, outdated, waiting_since,
};
pub(crate) use launch::{launch, put_facts, put_token, relaunch};
pub(crate) use limits::Size;
pub(crate) use plugs::{Plugged, plug_in};
pub(crate) use policy::{policy, tell_gate};
pub(crate) use room::check_room;
pub(crate) use tidy::Gone;
pub(crate) use up::{GATE_CA, down, ensure_up, hold, restart, up, up_here, update};

/// Where this program is in the box, for Linux.
pub(crate) const BOX_BIN: &str = "/usr/local/bin/openherd";

/// What runs in the box, as the agent: the helpers the runner calls there.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum InBox {
    /// Answers each CLI's first-run screens for the agent's folder, and writes the box's defaults.
    Seed {
        /// The agent's CLI.
        agent: String,
        /// The agent's folder.
        folder: String,
        /// OpenHerd's MCP server, if the agent has a key.
        url: String,
    },
    /// The agent's terminal: its CLI, and when the CLI quits (a Ctrl-C, say), a line that starts
    /// it again, in the same conversation, on Enter or when messages come.
    Session {
        /// What the runner tells it, as JSON: the agent's CLI, folder, names and conversation,
        /// what it hears first, and OpenHerd's MCP server.
        cfg: String,
    },
    /// Writes the person's connections to every agent app's config (`openherd connect`).
    Connect {
        /// The connections, as JSON: nothing secret.
        list: String,
        /// Only this agent CLI's config.
        cli: Option<String>,
    },
    /// Carries one connection from `openherd port` to a port on the box's `localhost`: its input
    /// goes there, and what comes back to its output.
    Relay {
        /// The port in the box.
        port: u16,
    },
    /// Shows an agent's terminal to a window on the person's computer: on its output, and hears
    /// keys and the window's size on its input (`crate::frames`), until that ends.
    Screen {
        /// The agent's name.
        name: String,
        /// The window's columns.
        cols: u16,
        /// Its rows.
        rows: u16,
    },
    /// The box's way to the gate, where it has no network to reach it by (on smolvm): its main
    /// program there.
    WayOut,
    /// Removes the folders and conversations of agents that left a while ago.
    Tidy {
        /// The agents, as JSON: each one's folder and conversation's id.
        list: String,
    },
}

/// Runs a helper in the box.
pub(crate) fn in_box(cmd: &InBox) -> anyhow::Result<()> {
    match cmd {
        InBox::Seed { agent, folder, url } => seed::seed(&crate::paths::home(), agent, folder, url),
        InBox::Session { cfg } => session::run(cfg),
        InBox::Connect { list, cli } => plugs::connect(&crate::paths::home(), list, cli.as_deref()),
        InBox::Relay { port } => crate::port::relay(*port),
        #[cfg(unix)]
        InBox::Screen { name, cols, rows } => screen::show(name, *cols, *rows),
        #[cfg(not(unix))]
        InBox::Screen { .. } => Err(crate::fail::stop!("It runs in the box, which is Linux.")),
        InBox::WayOut => crate::smol::way_out(),
        InBox::Tidy { list } => tidy::tidy(
            &crate::paths::home(),
            std::path::Path::new(crate::run::WORK),
            list,
        ),
    }
}
