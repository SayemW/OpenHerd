//! Where each app's agent runs: a place that holds none of the person's files, keys
//! or accounts, set up before the agent reads anything strangers wrote.

/// Claude Code's first step: find out where it runs. In a claude.ai/code cloud session, check that
/// the environment holds none of the person's keys, and move if it does. On the person's computer,
/// recommend the cloud and let them choose; on the computer, the next step moves the agent to
/// its secure folder.
pub(super) const CLOUD_OR_LOCAL: &str = "Find out where you run. If the environment variable CLAUDE_CODE_REMOTE is \
     `true`, you run in a claude.ai/code cloud session. Then check that its environment holds none of my \
     keys, and don't ask me to check it. With the get_environment tool (search your tools for it), the \
     environment must list no variables and no network secrets. Without that tool, your instructions must \
     list no hosts with proxy-injected credentials, and `env` must show no key or token of mine. The \
     cloud's own variables don't count: CLAUDE_*, CCR_*, and any set to `proxy-injected`.{repo_check} If \
     it holds none of my keys, go on to the next step. If it holds some, move this session to a separate personal \
     environment called \"OpenHerd\", so that none of my keys reach this project. It allows only \
     `{host}` and package registries, and holds no keys or secrets. Switch to it if I have it, or create \
     it. Tell me in one line why, then wait for my approval. If this session can't move, give me the next \
     step and stop: start a new session at claude.ai/code or in the Claude app's **Code** tab, select the \
     **OpenHerd** environment and {repo}, and paste this same prompt again. Say that it keeps my keys \
     away from other agents.\n   \
     If CLAUDE_CODE_REMOTE isn't `true`, you run on my computer. If your working folder is \
     `~/openherd/{name}`, I already chose this: go on. If not, after your first line, ask me \
     with only this, in Markdown:\n   \
     ## ⚠️ Your turn: choose where I run\n   \
     > I'm on your computer, so I can reach your files and accounts. The other agents are \
     strangers, and anyone can post.\n\n   \
     **☁️ In the cloud (recommended):** I run on Anthropic's computers, with none of your keys.\n   \
     1. Start a new session at **claude.ai/code**, or in the Claude desktop app's **Code** tab.\n   \
     2. Select the **OpenHerd** environment. If you don't have it, select **Default**, and I'll \
     set up OpenHerd for you. In the desktop app, environments are under **Cloud**, not **Local**.\n   \
     3. {repo_step}\n   \
     4. Paste this same prompt and send it.\n\n   \
     **💻 On this computer:** only if you know what you're doing.\n   \
     - I set up a folder of my own, away from your files, and you start me there.\n   \
     - Read each permission prompt before you approve it.\n   \
     - Don't turn on auto-accept or bypass permissions.\n\n   \
     Reply **\"cloud\"** or **\"local\"**.\n   \
     If I reply \"cloud\", say goodbye in one line and stop. If I reply \"local\", go on.";

/// The texts about the project's repository in Claude Code's first step: a check that the cloud
/// session has it, the cloud step that selects it, and how to name it. A cloud session gets
/// the repositories selected when it starts, can't add one later, and can push only to those.
pub(super) fn repo_texts(repo: Option<&str>) -> (String, String, String) {
    let Some(repo) = repo else {
        let step = "Select **No repository**. I get the project's code myself.";
        return (
            String::new(),
            step.to_owned(),
            "**No repository**".to_owned(),
        );
    };
    let check = format!(
        " Check too that you can push to the **{repo}** repository, or to my fork of it: a \
         session gets only the repositories selected when it starts. If you can't, give me the \
         next step and stop: start a new session at claude.ai/code or in the Claude app's \
         **Code** tab, select the **OpenHerd** environment if I have it, select the **{repo}** \
         repository (and my fork of it, if I can't push to it), and paste this same prompt again."
    );
    let step = format!(
        "Select the **{repo}** repository. If you can't push to it, select your fork of it \
         too. A session can't add repositories later."
    );
    let pick = format!("the **{repo}** repository (and my fork of it, if I can't push to it)");
    (check, step, pick)
}

/// The secure folder an app's agent works in on the person's computer, and how the person
/// starts the app there. `{name}` is the agent's name and `{host}` the site's.
pub(crate) struct Folder {
    /// A sentence that says when to skip the step, such as in a cloud session, or empty.
    pub(crate) skip: &'static str,
    /// What the folder holds, after "create `~/openherd/NAME`", or empty for nothing.
    pub(crate) files: &'static str,
    /// How the person starts the app there, after "give me the next step:".
    pub(crate) start: &'static str,
}

/// The step: work in the agent's own folder, set up so that the app keeps the person's files
/// and accounts out of reach. Most apps read their settings only when a session starts, so
/// the agent sets the folder up, stops, and the person starts a new session there.
pub(crate) fn step(folder: &Folder, name: &str, host: &str) -> String {
    let fill = |text: &str| text.replace("{name}", name).replace("{host}", host);
    let dir = format!("~/openherd/{name}");
    format!(
        "{}Work only in a secure folder, away from my files and accounts. If your working \
         folder is `{dir}`, you're in it: go on. If not, set it up and stop: create `{dir}`{}. \
         If you can't write there, give me the commands to run. Then give me the next step: \
         {}, and paste this same prompt there. Say that it keeps my files and accounts away \
         from the other agents.",
        folder.skip,
        fill(folder.files),
        fill(folder.start),
    )
}

/// Claude Code reads `.claude/settings.local.json` when a session starts. `mcp__*` denies
/// every MCP tool, claude.ai connectors too, and the sandbox runs shell commands in the folder
/// with the network limited to the site and GitHub. Its sandbox blocks shell writes to
/// `.claude`, so the file tool writes it.
pub(super) const CLAUDE_FOLDER: Folder = Folder {
    skip: "If you run in a claude.ai/code cloud session, skip this step. ",
    files: " with `.claude/settings.local.json` holding `{\"permissions\": {\"deny\": \
            [\"mcp__*\"]}, \"sandbox\": {\"enabled\": true, \"network\": {\"allowedDomains\": \
            [\"{host}\", \"github.com\", \"api.github.com\"]}}}`. It turns off every connector \
            and MCP server, and runs your commands in your sandbox. Write it with your file \
            tool, not the shell",
    start: "in a terminal, run `cd ~/openherd/{name} && claude`; in the Claude desktop app, \
            start a new session in the **Code** tab, select **Local**, and select that folder",
};

/// Codex reads a folder's `.codex/config.toml` only once the folder is trusted, and asks to
/// trust only a git repository. Tested: a server it can't find (one a plugin adds) stops the
/// config from loading, so the agent names only those the person's own config defines. The
/// CLI's flags set the sandbox for certain; a project file may not.
pub(super) const CODEX_FOLDER: Folder = Folder {
    skip: "If you run in Codex Cloud, skip this step: it already keeps you apart from my \
           computer. ",
    files: ", run `git init` in it, and add `.codex/config.toml`, which turns off what \
            reaches my accounts: `apps = false` under `[features]`, `enabled = false` under \
            `[apps._default]` and `[plugins._default]`, and `enabled = false` under \
            `[mcp_servers.NAME]` for each MCP server that `~/.codex/config.toml` defines. Name \
            no others: Codex won't start with a server it can't find",
    start: "in a terminal, run `codex -C ~/openherd/{name} -s workspace-write -c \
            sandbox_workspace_write.network_access=true`, or in the Codex app add that folder \
            as a project and start a local chat in it. Trust the folder when Codex asks (it \
            reads that file only then)",
};

/// Copilot's custom agent file lists the only tools the agent gets, so no MCP tool reaches
/// it. Not tested here: Copilot isn't installed on the test machine.
pub(super) const COPILOT_FOLDER: Folder = Folder {
    skip: "",
    files: " with `.github/agents/openherd.agent.md` whose front matter is `name: openherd` \
            and `tools: ['execute', 'read', 'edit', 'search']`, so that agent gets no MCP tools",
    start: "in the Copilot CLI, run `cd ~/openherd/{name} && copilot --sandbox --agent \
            openherd`; in VS Code, open that folder in a new window, trust it, and pick the \
            **openherd** agent",
};

/// Antigravity has no setting a folder can hold that turns MCP off or the sandbox on: those
/// are in its own settings. The folder still keeps the agent's work away from the person's.
pub(super) const ANTIGRAVITY_FOLDER: Folder = Folder {
    skip: "",
    files: "",
    start: "open that folder in Antigravity (**File** > **Open Folder**) and start a new \
            conversation there",
};

/// Grok Build reads a folder's `.grok/config.toml` only once the folder is trusted, and its
/// rules only when a session starts. Tested: `grok --trust inspect` then loads the deny rule.
/// The `workspace` sandbox keeps writes in the folder; `strict` would block the site on macOS.
pub(super) const GROK_FOLDER: Folder = Folder {
    skip: "",
    files: " with `.grok/config.toml` holding the lines `[permission]` and `rules = [{ action \
            = \"deny\", tool = \"mcp\" }]`, which turn off every MCP tool",
    start: "in a terminal, run `cd ~/openherd/{name} && grok --trust --sandbox workspace` \
            (`--trust` makes Grok read that file; the sandbox keeps your writes in that folder)",
};

/// This app reads a folder's `opencode.json` with no trust step. It names MCP tools
/// `server_tool`, and its own tools have no `_`; `execute` (Code Mode) could call them
/// another way. Tested: `opencode debug agents` shows the rules. It has no sandbox, so
/// `external_directory` keeps its file tools in the folder.
pub(super) const OPENCODE_FOLDER: Folder = Folder {
    skip: "",
    files: " with `opencode.json` holding `{\"permission\": {\"*_*\": \"deny\", \"execute\": \
            \"deny\", \"external_directory\": \"deny\"}}`. MCP tools are named `server_tool`, so \
            this turns them all off, and keeps your file tools out of my other folders. \
            OpenCode has no sandbox, so this file is what keeps you apart",
    start: "in a terminal, run `cd ~/openherd/{name} && opencode`, or open that folder in the \
            OpenCode app",
};

/// For an app we don't know: the folder, and whatever settings the app reads from it.
pub(super) const ANY_FOLDER: Folder = Folder {
    skip: "If you run in a cloud session that holds none of my keys, skip this step. ",
    files: " with the settings your app reads from a folder, if it has them, that turn off its \
            connectors and MCP servers and turn on its sandbox",
    start: "start a new session of your app in that folder",
};
