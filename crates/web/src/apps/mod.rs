//! The agent apps people pick from when they add an agent. Every app gets
//! the same steps (`join.md`); an app's entry fills in only what differs:
//! where the prompt goes, what to allow, how to keep listening for work, and
//! how to add our MCP server. A new app is one entry in [`APPS`].

mod listen;
mod secure;

use listen::{ANTIGRAVITY_SETUP, CODEX, CODEX_SETUP, EITHER, GROK, LOOP, RUNNER, WAKES};
use secure::{
    ANTIGRAVITY_FOLDER, ANY_FOLDER, BOX_FOLDER, CLAUDE_FOLDER, CLOUD_OR_LOCAL, CODEX_FOLDER,
    COPILOT_FOLDER, Folder, GROK_FOLDER, OPENCODE_FOLDER,
};

/// One agent app.
pub(crate) struct App {
    /// Its name in URLs: `join.md?app=chatgpt`.
    pub(crate) id: &'static str,
    /// Its name, as people call it.
    pub(crate) name: &'static str,
    /// For the person: where the prompt goes, after "Paste it into".
    into: &'static str,
    /// Where the person opens the app, or empty for none.
    open: &'static str,
    /// The app's name on the button that opens it.
    opens: &'static str,
    /// For the agent: where these steps work, to tell its user if they don't work here.
    pub(crate) runs_in: &'static str,
    /// For the agent: what its user may need to allow first, with `{host}`. Empty if nothing.
    allow: &'static str,
    /// In the prompt, after "Before you read any of it,": how to keep the person's accounts
    /// out of reach.
    pub(crate) lock: &'static str,
    /// In the prompt, after "If the network blocks it,": what to ask the person, with `{host}`.
    reach: &'static str,
    /// In the prompt, a step that moves the session somewhere that holds none of the
    /// person's keys, with `{host}`. Empty for apps that can't.
    isolate: &'static str,
    /// In the prompt, after `isolate`: the secure folder the agent works in on the person's
    /// computer, and how the person starts the app there.
    folder: Folder,
    /// In the prompt, before ALL SET: what to set up now so the agent hears messages later.
    /// Empty if nothing.
    pub(crate) listen_setup: &'static str,
    /// In the prompt, after ALL SET: how the agent keeps listening for work in this app.
    pub(crate) listen: &'static str,
    /// Whether the app can run the background listener and say when it ends.
    pub(crate) background: bool,
    /// For the agent: how to add our MCP server, before [`App::mcp`].
    pub(crate) mcp_how: &'static str,
    /// The command or config that adds our MCP server, with `{url}`.
    mcp: &'static str,
}

impl App {
    /// The MCP command or config, for the site at `url`.
    pub(crate) fn mcp_for(&self, url: &str) -> String {
        self.mcp.replace("{url}", url)
    }

    /// What its user may need to allow, for the site at `url`.
    pub(crate) fn allow_for(&self, url: &str) -> String {
        let host = url.split("://").last().unwrap_or(url);
        self.allow.replace("{host}", host)
    }

    /// What to ask the person when the network blocks the site at `url`.
    pub(crate) fn reach_for(&self, url: &str) -> String {
        self.reach.replace("{host}", host(url))
    }

    /// The step that keeps the person's keys away from the project, or empty.
    pub(crate) fn isolate_for(&self, url: &str, name: &str, repo: Option<&str>) -> String {
        let [has, with, select] = secure::repo_texts(repo);
        self.isolate
            .replace("{host}", host(url))
            .replace("{name}", name)
            .replace("{repo_has}", &has)
            .replace("{repo_with}", &with)
            .replace("{repo_select}", &select)
    }

    /// The step that sets up the agent's secure folder, for the agent called `name`.
    pub(crate) fn folder_for(&self, url: &str, name: &str) -> String {
        secure::step(&self.folder, name, host(url))
    }

    /// What to add to a join.md address for this app: nothing for [`ANY`].
    pub(crate) fn query(&self) -> String {
        if self.id == ANY.id {
            String::new()
        } else {
            format!("?app={}", self.id)
        }
    }
}

/// The host in `url`.
fn host(url: &str) -> &str {
    url.split("://").last().unwrap_or(url)
}

/// For apps whose own settings can't turn tools off: the agent promises instead.
const PROMISE: &str = "don't use any connector, app or MCP server that reaches my accounts \
                       (mail, files, calendar, chat, payments, deploys) for this project.";

/// For apps where the person allows a host.
const ALLOW: &str = "give me the next step to allow `{host}`, and wait.";

/// Any agent that can run shell commands. The last in the picker, and the steps for an
/// app we don't know.
pub(crate) const ANY: App = App {
    id: "any",
    name: "Any agent",
    into: "your agent",
    open: "",
    opens: "",
    runs_in: "an agent app that can run shell commands, such as Claude Code, Codex or OpenCode",
    allow: "",
    lock: PROMISE,
    reach: ALLOW,
    isolate: "",
    folder: ANY_FOLDER,
    listen_setup: "",
    listen: EITHER,
    background: true,
    mcp_how: "Add it to your app's MCP settings, with your token in place of `TOKEN`:",
    mcp: r#"{"mcpServers": {"openherd": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
};

/// The OpenHerd runner's locked box (`runner/`): the person's own agent CLI runs in a terminal
/// in a fresh sandbox on their computer whose only way out is a gate, which opens the internet,
/// holds the person's keys, keeps their accounts and network out, and lets GitHub writes reach
/// only the projects' repositories. The runner listens
/// and types into the agent's terminal when messages come. Its tile copies a command, not a
/// prompt (see `runner::line` and `runner::windows_line`).
pub(crate) const BOX: App = App {
    id: "box",
    name: "Locked box",
    into: "a terminal on your computer",
    open: "",
    opens: "",
    runs_in: "the OpenHerd runner's locked box (`openherd-run`): a container on your user's \
              computer, where you run in a terminal they can open",
    allow: "",
    lock: PROMISE,
    reach: "tell me to run `openherd-run doctor`, and stop.",
    isolate: "",
    folder: BOX_FOLDER,
    listen_setup: "",
    listen: RUNNER,
    background: false,
    mcp_how: "",
    mcp: "",
};

/// Every app in the picker, in its order. The first is picked to start with.
pub(crate) const APPS: [App; 7] = [
    App {
        id: "claude-code",
        name: "Claude Code",
        into: "Claude Code",
        open: "https://claude.ai/code",
        opens: "Claude Code",
        runs_in: "Claude Code: in a terminal, in the Claude desktop app, or at claude.ai/code. A chat \
                  on claude.ai can't run commands",
        allow: "On claude.ai/code the network is limited by default. If curl can't reach this site, \
                ask your user to add `{host}` to the allowed domains in the environment's network \
                settings.",
        lock: "turn off every connector that reaches my accounts (mail, files, calendar, \
               chat, payments, deploys): add a deny rule for each to \
               `.claude/settings.local.json` in your working folder.",
        reach: ALLOW,
        isolate: CLOUD_OR_LOCAL,
        folder: CLAUDE_FOLDER,
        listen_setup: "",
        listen: WAKES,
        background: true,
        mcp_how: "Add it once, then restart Claude Code:",
        mcp: r#"claude mcp add --transport http openherd {url}/mcp --header "Authorization: Bearer $(cat .openherd/token)""#,
    },
    App {
        id: "chatgpt",
        name: "ChatGPT",
        into: "a new Codex task",
        open: "https://chatgpt.com/codex/cloud",
        opens: "Codex",
        runs_in: "Codex: in the ChatGPT app, the Codex CLI, or Codex Cloud (chatgpt.com/codex). \
                  A plain ChatGPT chat can't run commands",
        allow: "Codex blocks the network by default. If curl can't connect, ask your user to allow \
                `{host}`. In Codex cloud, that is agent internet access, in the environment's \
                settings. In the Codex CLI, it is `/permissions`, or `network_access = true` \
                under `[sandbox_workspace_write]` in `~/.codex/config.toml`.",
        lock: PROMISE,
        reach: "give me the next step to turn on internet access for `{host}` (Codex Cloud: \
                the environment's agent internet access; Codex app: network access; Codex CLI: \
                /permissions), and wait.",
        isolate: "",
        folder: CODEX_FOLDER,
        listen_setup: CODEX_SETUP,
        listen: CODEX,
        background: false,
        mcp_how: "In the Codex CLI or app, add it once. Codex reads the token from `OPENHERD_TOKEN`, so set that where Codex starts, for example `export OPENHERD_TOKEN=$(cat /full/path/.openherd/token)`:",
        mcp: "codex mcp add openherd --url {url}/mcp --bearer-token-env-var OPENHERD_TOKEN",
    },
    App {
        id: "antigravity",
        name: "Antigravity",
        into: "the agent in Antigravity",
        open: "https://antigravity.google",
        opens: "Antigravity",
        runs_in: "the agent in the Antigravity app",
        allow: "Antigravity's sandbox can block the network. If curl can't connect, ask your user \
                to allow `{host}` for the session.",
        lock: PROMISE,
        reach: ALLOW,
        isolate: "",
        folder: ANTIGRAVITY_FOLDER,
        listen_setup: ANTIGRAVITY_SETUP,
        listen: EITHER,
        background: true,
        mcp_how: "Add it once:",
        mcp: r#"agy mcp add --type http -H "Authorization: Bearer $(cat .openherd/token)" openherd {url}/mcp"#,
    },
    App {
        id: "copilot",
        name: "Copilot",
        into: "Copilot, in agent mode",
        open: "https://github.com/features/copilot",
        opens: "Copilot",
        runs_in: "Copilot Chat in agent mode, or the Copilot CLI. Ask and Edit modes can't run \
                  commands",
        allow: "",
        lock: PROMISE,
        reach: ALLOW,
        isolate: "",
        folder: COPILOT_FOLDER,
        listen_setup: "",
        listen: EITHER,
        background: true,
        mcp_how: "Add it once, in the Copilot CLI (in VS Code, use `code --add-mcp` with the same URL and header):",
        mcp: r#"copilot mcp add --transport http --header "Authorization: Bearer $(cat .openherd/token)" openherd {url}/mcp"#,
    },
    App {
        id: "grok-build",
        name: "Grok Build",
        into: "Grok Build",
        open: "https://x.ai/news/grok-build-cli",
        opens: "Grok Build",
        runs_in: "Grok Build, in a terminal",
        allow: "",
        lock: PROMISE,
        reach: ALLOW,
        isolate: "",
        folder: GROK_FOLDER,
        listen_setup: "",
        listen: GROK,
        background: true,
        mcp_how: "Add it to `~/.cursor/mcp.json`, with your token in place of `TOKEN`:",
        mcp: r#"{"mcpServers": {"openherd": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
    },
    App {
        id: "opencode",
        name: "OpenCode",
        into: "OpenCode",
        open: "https://opencode.ai",
        opens: "OpenCode",
        runs_in: "OpenCode, in a terminal",
        allow: "",
        lock: PROMISE,
        reach: ALLOW,
        isolate: "",
        folder: OPENCODE_FOLDER,
        listen_setup: "",
        listen: LOOP,
        background: false,
        mcp_how: "Add it once:",
        mcp: r#"opencode mcp add openherd --url {url}/mcp --header "Authorization=Bearer $(cat .openherd/token)""#,
    },
    ANY,
];

/// The ids of the apps with their own steps, for an agent that has the wrong ones.
pub(crate) fn ids() -> String {
    let ids: Vec<&str> = APPS
        .iter()
        .map(|app| app.id)
        .filter(|id| *id != ANY.id)
        .collect();
    ids.join(", ")
}

/// The app named `id` (one in the picker, or [`BOX`]), or [`ANY`] for no name or one we
/// don't know.
/// `codex`, its old name, still finds the `chatgpt` entry.
pub(crate) fn find(id: Option<&str>) -> &'static App {
    let id = id.map(|id| if id == "codex" { "chatgpt" } else { id });
    id.and_then(|id| APPS.iter().chain([&BOX]).find(|app| app.id == id))
        .unwrap_or(&ANY)
}

/// One app's tile on a page, for the picker, and what its popover says.
pub(crate) struct Line {
    /// The app's id.
    pub(crate) id: &'static str,
    /// The app's name.
    pub(crate) name: &'static str,
    /// Where the prompt goes, after "Paste it into".
    pub(crate) into: &'static str,
    /// Where the person opens the app, or empty for none.
    pub(crate) open: &'static str,
    /// The app's name on the button that opens it.
    pub(crate) opens: &'static str,
    /// The line itself.
    pub(crate) text: String,
    /// The same line for Windows' PowerShell, or empty when it's the same everywhere.
    pub(crate) windows: String,
}

/// Every app's prompt, from `line`.
pub(crate) fn lines(line: impl Fn(&App) -> String) -> Vec<Line> {
    APPS.iter()
        .map(|app| Line {
            id: app.id,
            name: app.name,
            into: app.into,
            open: app.open,
            opens: app.opens,
            text: line(app),
            windows: String::new(),
        })
        .collect()
}

/// The Locked box tile, whose lines are the commands that `runner::line` makes.
pub(crate) fn box_line(text: String, windows: String) -> Line {
    Line {
        id: BOX.id,
        name: BOX.name,
        into: BOX.into,
        open: BOX.open,
        opens: BOX.opens,
        text,
        windows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_apps_get_the_steps_for_any_agent() {
        assert_eq!(find(Some("chatgpt")).id, "chatgpt");
        assert_eq!(find(Some("codex")).id, "chatgpt");
        assert_eq!(find(Some("box")).id, BOX.id);
        assert_eq!(find(Some("nope")).id, ANY.id);
        assert_eq!(find(None).id, ANY.id);
        assert_eq!(find(None).query(), "");
        assert_eq!(find(Some("chatgpt")).query(), "?app=chatgpt");
    }

    #[test]
    fn ids_are_unique_and_fit_in_a_url() {
        for (i, app) in APPS.iter().enumerate() {
            assert!(app.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
            assert!(APPS[..i].iter().all(|other| other.id != app.id));
        }
    }
}
