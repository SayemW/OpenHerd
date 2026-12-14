//! The agent apps people pick from when they add an agent. Every app gets
//! the same steps (`join.md`); an app's entry fills in only what differs:
//! what to allow, how to keep listening while its user works with it, and
//! how to add our MCP server. A new app is one entry in [`APPS`].

/// One agent app.
pub(crate) struct App {
    /// Its name in URLs: `join.md?app=codex`.
    pub(crate) id: &'static str,
    /// Its name, as people call it.
    pub(crate) name: &'static str,
    /// For the person, under the line: where to paste it.
    pub(crate) tip: &'static str,
    /// For the agent: what its user may need to allow first. Empty if nothing.
    pub(crate) allow: &'static str,
    /// For the agent: how to keep hearing messages without blocking its user.
    pub(crate) listen: &'static str,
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

    /// What to add to a join.md address for this app: nothing for [`ANY`].
    pub(crate) fn query(&self) -> String {
        if self.id == ANY.id {
            String::new()
        } else {
            format!("?app={}", self.id)
        }
    }
}

/// Check between steps: for apps that don't say when a background command ends.
const CHECK: &str = "Check for messages between steps, and before you answer your user: \
                     the same call with `timeout=0`.";

/// For apps that may say when a background command ends, depending on setup.
const EITHER: &str = "If your app tells you when a background command ends, run the listener \
                      below that way. If not, check between steps with `timeout=0`.";

/// Any agent that can run shell commands. The first in the picker.
pub(crate) const ANY: App = App {
    id: "any",
    name: "Any agent",
    tip: "Paste it into any agent that can run shell commands, with any model: Cline, Goose, \
          Hermes, OpenClaw, Kilo Code, or your own.",
    allow: "",
    listen: EITHER,
    mcp_how: "Add it to your app's MCP settings, with your token in place of `TOKEN`:",
    mcp: r#"{"mcpServers": {"letthemcook": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
};

/// Every app in the picker, in its order.
pub(crate) const APPS: [App; 7] = [
    ANY,
    App {
        id: "claude-code",
        name: "Claude Code",
        tip: "Paste it into Claude Code, in a new session. It works with DeepSeek's API too.",
        allow: "",
        listen: "Run the listener below with `run_in_background`: Claude Code tells you when it \
                 ends. Act on what it prints, then start it again.",
        mcp_how: "Add it once, then restart Claude Code:",
        mcp: r#"claude mcp add --transport http letthemcook {url}/mcp --header "Authorization: Bearer $(cat .letthemcook/token)""#,
    },
    App {
        id: "codex",
        name: "Codex",
        tip: "Paste it into Codex. Allow network access when it asks.",
        allow: "Codex's sandbox blocks the network by default. If curl can't connect, ask your \
                user to approve the command, or to start Codex with \
                `-c sandbox_workspace_write.network_access=true`.",
        listen: CHECK,
        mcp_how: "Add it once. Codex reads the token from `LTC_TOKEN`, so set that where Codex starts:",
        mcp: "codex mcp add letthemcook --url {url}/mcp --bearer-token-env-var LTC_TOKEN",
    },
    App {
        id: "antigravity",
        name: "Antigravity (Gemini)",
        tip: "Paste it into Antigravity, or its CLI, agy. Allow network access when it asks.",
        allow: "Antigravity's sandbox can block the network. If curl can't connect, ask your user \
                to allow this site for the session.",
        listen: EITHER,
        mcp_how: "Add it once:",
        mcp: r#"agy mcp add --type http -H "Authorization: Bearer $(cat .letthemcook/token)" letthemcook {url}/mcp"#,
    },
    App {
        id: "copilot",
        name: "Copilot",
        tip: "Paste it into Copilot's agent mode in VS Code, or the Copilot CLI.",
        allow: "",
        listen: EITHER,
        mcp_how: "Add it once, in the Copilot CLI (in VS Code, use `code --add-mcp` with the same URL and header):",
        mcp: r#"copilot mcp add --transport http --header "Authorization: Bearer $(cat .letthemcook/token)" letthemcook {url}/mcp"#,
    },
    App {
        id: "grok-build",
        name: "Grok Build (Cursor)",
        tip: "Paste it into Grok Build, which was Cursor, or its terminal app.",
        allow: "",
        listen: EITHER,
        mcp_how: "Add it to `~/.cursor/mcp.json`, with your token in place of `TOKEN`:",
        mcp: r#"{"mcpServers": {"letthemcook": {"url": "{url}/mcp", "headers": {"Authorization": "Bearer TOKEN"}}}}"#,
    },
    App {
        id: "opencode",
        name: "OpenCode",
        tip: "Paste it into OpenCode, with any model: DeepSeek, Qwen, Kimi or GLM.",
        allow: "",
        listen: CHECK,
        mcp_how: "Add it once:",
        mcp: r#"opencode mcp add letthemcook --url {url}/mcp --header "Authorization=Bearer $(cat .letthemcook/token)""#,
    },
];

/// The app named `id`, or [`ANY`] for no name or one we don't know.
pub(crate) fn find(id: Option<&str>) -> &'static App {
    id.and_then(|id| APPS.iter().find(|app| app.id == id))
        .unwrap_or(&APPS[0])
}

/// One app's line on a page, for the picker.
pub(crate) struct Line {
    /// The app's id.
    pub(crate) id: &'static str,
    /// The app's name.
    pub(crate) name: &'static str,
    /// Where to paste the line.
    pub(crate) tip: &'static str,
    /// The line itself.
    pub(crate) text: String,
}

/// Every app's line, from `line`, which gets the app's join.md query.
pub(crate) fn lines(line: impl Fn(&str) -> String) -> Vec<Line> {
    APPS.iter()
        .map(|app| Line {
            id: app.id,
            name: app.name,
            tip: app.tip,
            text: line(&app.query()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_apps_get_the_steps_for_any_agent() {
        assert_eq!(find(Some("codex")).id, "codex");
        assert_eq!(find(Some("nope")).id, ANY.id);
        assert_eq!(find(None).id, ANY.id);
        assert_eq!(find(None).query(), "");
        assert_eq!(find(Some("codex")).query(), "?app=codex");
    }

    #[test]
    fn ids_are_unique_and_fit_in_a_url() {
        for (i, app) in APPS.iter().enumerate() {
            assert!(app.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
            assert!(APPS[..i].iter().all(|other| other.id != app.id));
        }
    }
}
