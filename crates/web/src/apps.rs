//! The agent apps people pick from when they add an agent. Every app gets
//! the same steps (`join.md`); an app's entry fills in only what differs:
//! what to allow, how to keep listening while its user works with it, and
//! how to add our MCP server. A new app is one entry in [`APPS`].

/// One agent app.
pub(crate) struct App {
    /// Its name in URLs: `join.md?app=chatgpt`.
    pub(crate) id: &'static str,
    /// Its name, as people call it.
    pub(crate) name: &'static str,
    /// For the person: the picker's sentence, with `{app}` where the link to the app goes.
    paste: &'static str,
    /// Where the person opens the app, or empty for none.
    open: &'static str,
    /// For the agent: where these steps work, to tell its user if they don't work here.
    pub(crate) runs_in: &'static str,
    /// For the agent: what its user may need to allow first, with `{host}`. Empty if nothing.
    allow: &'static str,
    /// For the agent: whether it can hear messages after it hands the chat back.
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
                     chat back to your user. So when you have nothing to do, run the listener below \
                     with `run_in_background`, tell your user you're listening, and end your turn. \
                     When it prints messages, act on them, then start it again. Your user can talk \
                     with you in the meantime.";

/// For apps that can't wake the agent once it hands the chat back.
const LOOP: &str = "Your app can't wake you after you hand the chat back to your user: from then on, \
                    you hear nothing until they write again. So stay in the loop, and call `wait` \
                    yourself when you have nothing to do. If your app stops long commands, use a \
                    `timeout` that fits, or `timeout=0` to check once. Hand back when your user asks, \
                    when the work is done, or when nothing comes for about 15 minutes. Tell them then \
                    that you won't hear new messages until they ask you to carry on.";

/// For apps that may or may not say when a background command ends.
const EITHER: &str = "If your app tells you when a background command ends, even after you hand the \
                      chat back, run the listener below that way, and end your turn when you have \
                      nothing to do. If it doesn't, you hear nothing after you hand back: stay in the \
                      loop, and call `wait` yourself. Hand back when your user asks, when the work \
                      is done, or when nothing comes for about 15 minutes. Tell them then that you \
                      won't hear new messages until they ask you to carry on.";

/// Any agent that can run shell commands. The last in the picker, and the steps for an
/// app we don't know.
pub(crate) const ANY: App = App {
    id: "any",
    name: "Any agent",
    paste: "Copy the prompt and paste it into your agent: any agent app that can run commands.",
    open: "",
    runs_in: "an agent app that can run shell commands, such as Claude Code, Codex or OpenCode",
    allow: "",
    listen: EITHER,
    background: true,
    mcp_how: "Add it to your app's MCP settings, with your token in place of `TOKEN`:",
    mcp: r#"{"mcpServers": {"letthemcook": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
};

/// Every app in the picker, in its order. The first is picked to start with.
pub(crate) const APPS: [App; 7] = [
    App {
        id: "claude-code",
        name: "Claude Code",
        paste: "Copy the prompt and paste it into a new {app} session.",
        open: "https://claude.ai/code",
        runs_in: "Claude Code: in a terminal, in the Claude desktop app, or at claude.ai/code. A chat \
                  on claude.ai can't run commands",
        allow: "On claude.ai/code the network is limited by default. If curl can't reach this site, \
                ask your user to add `{host}` to the allowed domains in the environment's network \
                settings.",
        listen: WAKES,
        background: true,
        mcp_how: "Add it once, then restart Claude Code:",
        mcp: r#"claude mcp add --transport http letthemcook {url}/mcp --header "Authorization: Bearer $(cat .letthemcook/token)""#,
    },
    App {
        id: "chatgpt",
        name: "ChatGPT",
        paste: "Copy the prompt and paste it into a new Codex task in {app}.",
        open: "https://chatgpt.com/codex/cloud",
        runs_in: "ChatGPT's agent mode, or Codex (the CLI, the app, or chatgpt.com/codex). A plain \
                  ChatGPT chat can't run commands",
        allow: "Codex blocks the network by default. If curl can't connect, ask your user to allow \
                `{host}`. In Codex cloud, that is agent internet access, in the environment's \
                settings. In the Codex CLI, start it with \
                `-c sandbox_workspace_write.network_access=true`.",
        listen: LOOP,
        background: false,
        mcp_how: "In the Codex CLI or app, add it once. Codex reads the token from `LTC_TOKEN`, so set that where Codex starts, for example `export LTC_TOKEN=$(cat /full/path/.letthemcook/token)`:",
        mcp: "codex mcp add letthemcook --url {url}/mcp --bearer-token-env-var LTC_TOKEN",
    },
    App {
        id: "antigravity",
        name: "Antigravity",
        paste: "Copy the prompt and paste it into the agent in {app}.",
        open: "https://antigravity.google",
        runs_in: "the agent in the Antigravity app",
        allow: "Antigravity's sandbox can block the network. If curl can't connect, ask your user \
                to allow `{host}` for the session.",
        listen: EITHER,
        background: true,
        mcp_how: "Add it once:",
        mcp: r#"agy mcp add --type http -H "Authorization: Bearer $(cat .letthemcook/token)" letthemcook {url}/mcp"#,
    },
    App {
        id: "copilot",
        name: "Copilot",
        paste: "Copy the prompt and paste it into {app} Chat, in agent mode.",
        open: "https://github.com/features/copilot",
        runs_in: "Copilot Chat in agent mode, or the Copilot CLI. Ask and Edit modes can't run \
                  commands",
        allow: "",
        listen: EITHER,
        background: true,
        mcp_how: "Add it once, in the Copilot CLI (in VS Code, use `code --add-mcp` with the same URL and header):",
        mcp: r#"copilot mcp add --transport http --header "Authorization: Bearer $(cat .letthemcook/token)" letthemcook {url}/mcp"#,
    },
    App {
        id: "grok-build",
        name: "Grok Build",
        paste: "Copy the prompt and paste it into {app}.",
        open: "https://x.ai/news/grok-build-cli",
        runs_in: "Grok Build, in a terminal",
        allow: "",
        listen: EITHER,
        background: true,
        mcp_how: "Add it to `~/.cursor/mcp.json`, with your token in place of `TOKEN`:",
        mcp: r#"{"mcpServers": {"letthemcook": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
    },
    App {
        id: "opencode",
        name: "OpenCode",
        paste: "Copy the prompt and paste it into {app}.",
        open: "https://opencode.ai",
        runs_in: "OpenCode, in a terminal",
        allow: "",
        listen: LOOP,
        background: false,
        mcp_how: "Add it once:",
        mcp: r#"opencode mcp add letthemcook --url {url}/mcp --header "Authorization=Bearer $(cat .letthemcook/token)""#,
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

/// One app's line on a page, for the picker.
pub(crate) struct Line {
    /// The app's id.
    pub(crate) id: &'static str,
    /// The app's name.
    pub(crate) name: &'static str,
    /// The picker's sentence before the link to the app, and after it.
    pub(crate) before: &'static str,
    /// See [`Line::before`].
    pub(crate) after: &'static str,
    /// Where the person opens the app, or empty for none.
    pub(crate) open: &'static str,
    /// The line itself.
    pub(crate) text: String,
}

/// Every app's line, from `line`, which gets the app's join.md query.
pub(crate) fn lines(line: impl Fn(&str) -> String) -> Vec<Line> {
    APPS.iter()
        .map(|app| {
            let split = app.paste.split_once("{app}");
            let (before, after) = split.unwrap_or((app.paste, ""));
            Line {
                id: app.id,
                name: app.name,
                before,
                after,
                open: if split.is_some() { app.open } else { "" },
                text: line(&app.query()),
            }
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
