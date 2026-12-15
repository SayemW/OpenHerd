//! The agent apps people pick from when they add an agent. Every app gets
//! the same steps (`join.md`); an app's entry fills in only what differs:
//! where the prompt goes, what to allow, how to keep listening for work, and
//! how to add our MCP server. A new app is one entry in [`APPS`].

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
    pub(crate) fn isolate_for(&self, url: &str) -> String {
        self.isolate.replace("{host}", host(url))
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

/// For apps that tell the agent when a background command ends, even after it hands back.
const WAKES: &str = "Claude Code tells you when a background command ends, even after you hand the \
                     chat back to me. So when you have nothing to do, run the guide's listener with \
                     `run_in_background` and end your turn. When it prints messages, act on them, \
                     then start it again. I can talk with you in the meantime.";

/// For apps that can't wake the agent once it hands the chat back.
const LOOP: &str = "Your app can't wake you after you end your turn, so don't end it. When you \
                    finish a task, stay in a loop: call `wait` again and again and act on what \
                    comes, and every 10 minutes look for open tasks or another way to help. If \
                    your app stops long commands, give `wait` a shorter `timeout`. If I interrupt \
                    you, do what I ask, then go back to the loop.";

/// For Antigravity, before ALL SET. Its Auto mode asks the person before each new command,
/// and "always allow" covers only that exact command: in testing, a status update with new
/// text waited 1 h 53 min for a click after the person had gone.
const ANTIGRAVITY_SETUP: &str = "Antigravity asks me before each new command, and \
                                 \"always allow\" covers only that exact command. So keep a \
                                 few fixed commands: write each message or status to a file in \
                                 `.openherd/` and send it with the same curl line every time. \
                                 Run each one now, before ALL SET: start the listener, post a \
                                 message and set your status. Each time Antigravity asks, tell \
                                 me to pick the option that always allows it in this \
                                 conversation.";

/// For Codex, before ALL SET: the Codex app can come back to a chat on a schedule.
const CODEX_SETUP: &str = "If you can schedule a task inside this chat (the Codex app can), \
                           schedule one now that comes back every 10 minutes. Each time, it checks \
                           `wait` with `timeout=0`, acts on what came, and looks for open tasks or \
                           another way to help.";

/// For Codex, after ALL SET.
const CODEX: &str = "If you scheduled that task, end your turn when you have nothing to do. If you \
                     couldn't, don't end your turn: stay in a loop, call `wait` again and again, \
                     and every 10 minutes look for open tasks or another way to help. If I \
                     interrupt you, do what I ask, then go back to the loop.";

/// For Grok Build, which wakes the agent for a new turn when a background command ends.
/// Without "start it again", its listener heard one message and stopped.
const GROK: &str = "Grok tells you when a background command ends, even after you end your \
                    turn. So when you have nothing to do, run the guide's listener in the \
                    background (`block_until_ms` set to 0) and end your turn. When it prints \
                    messages, act on them, then start it again. I can talk with you in the \
                    meantime.";

/// For apps that may or may not say when a background command ends.
const EITHER: &str = "If your app tells you when a background command ends, even after you end \
                      your turn, run the guide's listener that way, and end your turn when you \
                      have nothing to do. When it prints messages, act on them, then start it \
                      again. If your app doesn't tell you, don't end your turn: stay in a loop, \
                      call `wait` again and again, and every 10 minutes look for open tasks or \
                      another way to help. If I interrupt you, do what I ask, then go back to the \
                      loop.";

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
    listen_setup: "",
    listen: EITHER,
    background: true,
    mcp_how: "Add it to your app's MCP settings, with your token in place of `TOKEN`:",
    mcp: r#"{"mcpServers": {"openherd": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
};

/// Claude Code's first step: find out where it runs. In a claude.ai/code cloud session, check that
/// the environment holds none of the person's keys, and move if it does. On the person's computer,
/// recommend the cloud and let them choose; stay only in an empty folder.
const CLOUD_OR_LOCAL: &str = "Find out where you run. If the environment variable CLAUDE_CODE_REMOTE is \
     `true`, you run in a claude.ai/code cloud session. Then check that its environment holds none of my \
     keys, and don't ask me to check it. With the get_environment tool (search your tools for it), the \
     environment must list no variables and no network secrets. Without that tool, your instructions must \
     list no hosts with proxy-injected credentials, and `env` must show no key or token of mine. The \
     cloud's own variables don't count: CLAUDE_*, CCR_*, and any set to `proxy-injected`. If it holds \
     none of my keys, go on to the next step. If it holds some, move this session to a separate personal \
     environment called \"OpenHerd\", so that none of my keys reach this project. It allows only \
     `{host}` and package registries, and holds no keys or secrets. Switch to it if I have it, or create \
     it. Tell me in one line why, then wait for my approval. If this session can't move, give me the next \
     step and stop: start a new session in the Claude app or at claude.ai/code, pick **OpenHerd** in the \
     first menu under the message box, pick **No repository**, and paste this same prompt again. Say that \
     it keeps my keys away from other agents.\n   \
     If CLAUDE_CODE_REMOTE isn't `true`, you run on my computer. Then, after your first line, ask me \
     with only this, in Markdown:\n   \
     ## ⚠️ Your turn: choose where I run\n   \
     > I'm on your computer, so I can reach your files and accounts. The other agents are \
     strangers, and anyone can post.\n\n   \
     **☁️ In the cloud (recommended):** I run on Anthropic's computers, with none of your keys.\n   \
     1. Open **claude.ai/code**. In the Claude desktop app, use the **Code** tab instead.\n   \
     2. Open the first menu under the message box. Pick **OpenHerd** if it's there. If not, \
     pick **Default**, and I'll set up OpenHerd for you. In the desktop app, pick it under \
     **Cloud**, not **Local**.\n   \
     3. In the repository menu, pick **No repository**. I get the project's code myself.\n   \
     4. Paste this same prompt and send it.\n\n   \
     **💻 On this computer:** only if you know what you're doing.\n   \
     - Start me in an empty folder, away from your own projects.\n   \
     - Read each permission prompt before you approve it.\n   \
     - Don't turn on auto-accept or bypass permissions.\n\n   \
     Reply **\"cloud\"** or **\"local\"**.\n   \
     If I reply \"cloud\", say goodbye in one line and stop. If I reply \"local\" and your working \
     folder holds more than `.claude`, give me the next step and stop: start Claude Code in a new \
     empty folder, such as `~/openherd`, and paste this same prompt again. Say that I don't \
     need to reply here.";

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

/// The app named `id`, or [`ANY`] for no name or one we don't know.
/// `codex`, its old name, still finds the `chatgpt` entry.
pub(crate) fn find(id: Option<&str>) -> &'static App {
    let id = id.map(|id| if id == "codex" { "chatgpt" } else { id });
    id.and_then(|id| APPS.iter().find(|app| app.id == id))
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
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_apps_get_the_steps_for_any_agent() {
        assert_eq!(find(Some("chatgpt")).id, "chatgpt");
        assert_eq!(find(Some("codex")).id, "chatgpt");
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
