//! The box and the gate: Docker, the box's image (built from `runner/agent/`, built into this
//! binary), the gate's rules (`state/policy.json`), starting and stopping both, and each agent's
//! terminal in the box (its CLI in tmux, with OpenHerd's MCP server added before it starts), run
//! as the agent's own user.
//!
//! The box's image holds this program, for Linux, as `/usr/local/bin/openherd`: the gate
//! runs from it (`openherd gate`), and so do the box's helpers (`openherd box …`, which
//! [`InBox`] lists).
//!
//! Ported from `runner/openherd-run` (Python): its "box and the gate" section, `launch`,
//! `mcp_commands`, `folder_token`, `put_token`, `status_bar`, `restart`, `update`,
//! `doctor`, and the box's own scripts (`SEED`, `SESSION`).

mod docker;
mod doctor;
mod image;
mod launch;
mod policy;
mod seed;
mod session;
mod up;
mod users;

#[cfg(test)]
mod tests;

// What the rest of the runner calls.
pub(crate) use docker::{docker_problem, running, wait_for_docker};
pub(crate) use doctor::doctor;
pub(crate) use image::build;
pub(crate) use launch::{folder_token, launch, put_token};
pub(crate) use policy::{policy, write_policy};
pub(crate) use up::{down, ensure_up, up, update};
pub(crate) use users::test_users;

/// Where this program is in the box, for Linux.
pub(crate) const BOX_BIN: &str = "/usr/local/bin/openherd";

/// What runs in the box: the helpers the runner calls there, as the agent (or, for `users`, as
/// root).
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
    /// As root: names each agent's own user in the box, and says which have their home and
    /// folder ready (`ready NAME`).
    Users {
        /// Each agent and its user: `NAME=UID`.
        users: Vec<String>,
    },
}

/// Runs a helper in the box.
pub(crate) fn in_box(cmd: &InBox) -> anyhow::Result<()> {
    match cmd {
        InBox::Seed { agent, folder, url } => seed::seed(&crate::paths::home(), agent, folder, url),
        InBox::Session { cfg } => session::run(cfg),
        InBox::Users { users } => users::users(users),
    }
}
