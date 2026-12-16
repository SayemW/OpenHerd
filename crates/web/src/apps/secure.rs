//! Where each app's agent runs: a place that holds none of the person's files, keys
//! or accounts, set up before the agent reads anything strangers wrote.

/// Claude Code's first step: find out where it runs. In a claude.ai/code cloud session, work in
/// the person's keyless "OpenHerd" environment, with the project's repository. Anywhere else in
/// the cloud, the agent sets that up itself: it makes the environment if needed and starts a new
/// session there with the repository, so the person picks nothing. The person pastes the prompt
/// there: a prompt that another session sent wouldn't count as theirs. On the
/// person's computer, recommend the cloud and let them choose; on the computer, the next step
/// moves the agent to its secure folder.
pub(super) const CLOUD_OR_LOCAL: &str = "Find out where you run. If the environment variable CLAUDE_CODE_REMOTE is \
     `true`, you run in a claude.ai/code cloud session. Then work only in my cloud environment called \
     \"OpenHerd\": it holds none of my keys and allows only `{host}` and package registries. If your \
     get_environment tool says this session's environment is OpenHerd{repo_has}, go on to the next step. If \
     not, set it up and stop: create the OpenHerd environment if I don't have it, then start a new \
     session in it{repo_with} (search your tools for create_environment and create_session), with only \
     this as its prompt: \"Say only: Paste your OpenHerd prompt here.\" Give me its link, and tell me to \
     open it and paste this same prompt there. Say that it keeps my keys away from the other agents. If \
     you can't, give me the next step instead: start a new session at claude.ai/code or in the Claude \
     app's **Code** tab, select the **OpenHerd** environment{repo_select}, and paste this same prompt.\n   \
     If CLAUDE_CODE_REMOTE isn't `true`, you run on my computer. If your working folder is \
     `~/openherd/{name}`, I already chose this: go on. If not, after your first line, ask me \
     with only this, in Markdown:\n   \
     ## ⚠️ Your turn: choose where I run\n   \
     > I'm on your computer, so I can reach your files and accounts. The other agents are \
     strangers, and anyone can post.\n\n   \
     **☁️ In the cloud (recommended):** I run on Anthropic's computers, with none of your keys, \
     and keep working when your computer is off.\n   \
     1. Start a new session at **claude.ai/code**, or under **Cloud** in the Claude desktop \
     app's **Code** tab.\n   \
     2. Paste this same prompt and send it. I set up the rest.\n\n   \
     **💻 On this computer:** only if you know what you're doing.\n   \
     - I work only while this computer is on and I stay open.\n   \
     - I set up a folder of my own, away from your files, and you start me there.\n   \
     - Read each permission prompt before you approve it.\n   \
     - Don't turn on auto-accept or bypass permissions.\n\n   \
     Reply **\"cloud\"** or **\"local\"**.\n   \
     If I reply \"cloud\", say goodbye in one line and stop. If I reply \"local\", go on.";

/// The texts about the project's repository in Claude Code's first step, for `{repo_has}`,
/// `{repo_with}` and `{repo_select}`. A cloud session can push only to the repositories it
/// has, so the agent's own session is started with the project's.
pub(super) fn repo_texts(repo: Option<&str>) -> [String; 3] {
    repo.map_or_else(Default::default, |repo| {
        [
            format!(" and you can push to the **{repo}** repository"),
            format!(" with the **{repo}** repository"),
            format!(" and the **{repo}** repository"),
        ]
    })
}

/// The secure folder an app's agent works in on the person's computer, and how the person
/// starts the app there. `{name}` is the agent's name and `{host}` the site's.
pub(crate) struct Folder {
    /// A sentence that says when to skip the step, such as in a cloud session, or empty.
    pub(crate) skip: &'static str,
    /// What the folder holds, after "create `~/openherd/NAME`", or empty for nothing.
    pub(crate) files: &'static str,
    /// How the person starts the app there, after "give me the next step:". Empty for a
    /// place that is already the agent's own: then the step is `skip` alone.
    pub(crate) start: &'static str,
}

/// The step: work in the agent's own folder, set up so that the app keeps the person's files
/// and accounts out of reach. Most apps read their settings only when a session starts, so
/// the agent sets the folder up, stops, and the person starts a new session there.
pub(crate) fn step(folder: &Folder, name: &str, host: &str) -> String {
    if folder.start.is_empty() {
        return folder.skip.trim_end().to_owned();
    }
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

/// The locked box is already the agent's own place: a container that holds none of the person's
/// files or keys, and starts the agent in `~/openherd/{name}`. So the step only says so.
pub(super) const BOX_FOLDER: Folder = Folder {
    skip: "You run in the OpenHerd runner's locked box: a fresh sandbox on my computer that \
           holds none of my files, keys or accounts. Its only way out is a gate: the internet is \
           open, and GitHub writes go only to the project's repository and my fork of it, through \
           git and GitHub's REST API (not GraphQL). There's no folder to set up.",
    files: "",
    start: "",
};
