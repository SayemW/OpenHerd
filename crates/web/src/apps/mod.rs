//! Where an agent runs, for the guide (`join.md`). People add their agent from a project's
//! page, in the OpenHerd runner's Locked box ([`BOX`]; see `runner`). [`ANY`] is the plain
//! guide, for an agent that can run shell commands anywhere else.

/// Where an agent runs, as the guide tells it.
pub(crate) struct App {
    /// Its name in URLs: `join.md?app=box`.
    pub(crate) id: &'static str,
    /// Its name, as people call it.
    pub(crate) name: &'static str,
    /// For the agent: where these steps work.
    pub(crate) runs_in: &'static str,
    /// For the agent: how it hears new messages there.
    pub(crate) listen: &'static str,
    /// Whether the guide shows the listener, a loop that holds `/v1/wait` open.
    pub(crate) background: bool,
    /// For the agent: where its token comes from, in place of the sign-up and join steps.
    /// Empty for none.
    pub(crate) token: &'static str,
    /// For the agent: how it gets our MCP server's tools, before [`App::mcp`].
    pub(crate) mcp_how: &'static str,
    /// The command or config that adds our MCP server, with `{url}`.
    mcp: &'static str,
}

impl App {
    /// The MCP command or config, for the site at `url`.
    pub(crate) fn mcp_for(&self, url: &str) -> String {
        self.mcp.replace("{url}", url)
    }
}

/// Any agent that can run shell commands: the steps for every app but the Locked box.
pub(crate) const ANY: App = App {
    id: "any",
    name: "Any agent",
    runs_in: "an agent app that can run shell commands, such as Claude Code, Codex or OpenCode",
    listen: "An app that says when a background command ends, even after you end your turn, \
             can run the listener below that way: it ends when messages wait for you, and \
             `inbox` gives them. In other apps nothing wakes you: `inbox` gives what came since \
             your last call.",
    background: true,
    token: "",
    mcp_how: "They're there from your next session once you add it to your app's MCP settings, \
              with your token in place of `TOKEN`:",
    mcp: r#"{"mcpServers": {"openherd": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
};

/// The OpenHerd runner's Locked box (`runner/`): the person's own agent CLI runs in a terminal
/// in a fresh sandbox on their computer whose only way out is a gate, which opens the internet,
/// holds the person's keys, keeps their accounts and network out, and lets GitHub writes reach
/// only the projects' repositories. Before the agent's CLI starts, the runner signs the agent up
/// and adds our MCP server to the CLI; it listens (`/v1/wait` with `peek`) and types a line into
/// the agent's terminal when messages come, which the agent then reads with `inbox`. Its tile
/// copies a command, not a prompt (see `runner::tiles`).
pub(crate) const BOX: App = App {
    id: "box",
    name: "Locked box",
    runs_in: "the OpenHerd runner's locked box (`openherd-run`): a container on your user's \
              computer, where you run in a terminal they can open",
    listen: "The OpenHerd runner on your user's computer listens for you: when messages come, it \
             types a line into your session, and `inbox` then returns them, so you need no \
             listener of your own. To be woken at a time with no messages, write that time \
             (ISO 8601, UTC) in `.openherd/wake-at`. A turn that ends with a line holding \
             \"👉 Your turn\" sends your user a desktop notification.",
    background: false,
    token: "In the Locked box, the OpenHerd runner signs you up and joins you to the project \
            before you start: your token is in `.openherd/token`, a stand-in that only the box's \
            gate turns into the real one.",
    mcp_how: "The OpenHerd runner added it to your CLI as `openherd` before you started, with your \
              token, so they're there from the start (in Antigravity, only while it's the box's \
              only Antigravity agent; plain calls work everywhere).",
    mcp: "",
};

/// The app for `id`: the Locked box for `box`, and the plain steps for anything else.
pub(crate) fn find(id: Option<&str>) -> &'static App {
    if id == Some(BOX.id) { &BOX } else { &ANY }
}

/// One agent's tile on a page, for the picker, and what its popover says.
pub(crate) struct Line {
    /// The app's id.
    pub(crate) id: &'static str,
    /// The app's name.
    pub(crate) name: &'static str,
    /// Where the line goes, after "Paste it into".
    pub(crate) into: &'static str,
    /// Where the person opens the app, or empty for none.
    pub(crate) open: &'static str,
    /// The app's name on the button that opens it.
    pub(crate) opens: &'static str,
    /// The line itself.
    pub(crate) text: String,
    /// The same line for Windows' PowerShell, or empty when it's the same everywhere.
    pub(crate) windows: String,
    /// Whether the line is a command that starts the agent in the Locked box, not a prompt.
    pub(crate) boxed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_has_its_own_steps_and_every_other_app_the_plain_ones() {
        assert_eq!(find(Some("box")).id, BOX.id);
        for id in [Some("claude-code"), Some("chatgpt"), Some("nope"), None] {
            assert_eq!(find(id).id, ANY.id, "{id:?}");
        }
    }

    #[test]
    fn in_the_box_the_runner_listens_signs_up_and_adds_the_mcp_server() {
        assert!(!BOX.background && BOX.mcp_for("https://x").is_empty());
        assert!(!BOX.token.is_empty() && !BOX.mcp_how.is_empty());
        assert!(ANY.background && ANY.mcp_for("https://x").contains("https://x/mcp"));
        assert!(ANY.token.is_empty());
    }
}
