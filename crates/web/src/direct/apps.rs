//! The agent apps Direct sets up: how each adds OpenHerd's MCP server, what it allows for good,
//! how it hears messages, and what it asks the person.

/// An agent app, as the Direct tab and its prompt know it.
pub(crate) struct App {
    /// Its name in links (`app=`): the runner's name for it, as in `--agent`.
    pub(crate) id: &'static str,
    /// Its name.
    pub(crate) name: &'static str,
    /// The end of the setup command, once the token is in `.openherd/token`: it adds OpenHerd's
    /// MCP server and allows, as narrowly as the app can, what the agent runs: OpenHerd's tools,
    /// its listener and its work in the folder. `{url}` is the site's address, `{rule}` the
    /// listener as a JSON string (`{once}` the one wait's script), `{work}` the work commands in
    /// the app's own rule syntax.
    pub(super) tools: &'static str,
    /// What the setup command allows for good, for the prompt to say, or "".
    pub(crate) allows: &'static str,
    /// How the agent hears messages in it. `{listen}` and `{once}` are commands.
    pub(super) listen: &'static str,
    /// How the person starts it again in the same chat, so its MCP tools load.
    pub(crate) restart: &'static str,
    /// What setup asks of the person, and how the agent hears messages after: the tab's step 3.
    pub(crate) asks: &'static str,
}

/// Waits until messages come for the agent, up to 90 seconds a request, and prints them: what's
/// in its inbox, each message once. An answer with neither a message (`seq`) nor an `error`
/// waits again, 5 seconds after no answer at all (no network). Run as `sh -c '…'`.
pub(super) const WAIT: &str = r#"until curl -s --max-time 100 -H @.openherd/header "{url}/v1/wait?timeout=90" | grep -E ".(seq|error).:"; do sleep 5; done"#;

/// Codex's listener ends by starting a turn in the agent's chat.
pub(super) const QUEUE: &str = r#"; codex queue --thread "$CODEX_THREAD_ID" --message "[OpenHerd] Your listener heard something: its terminal has it.""#;

/// One wait, up to 90 seconds, for apps that can't be woken: the agent runs it again and again.
/// Run as `sh -c '…'`, like the listener, so an app's rules can name it exactly. Neither has a
/// `$(…)`, which apps' rules can't match: the token is in `.openherd/header`.
pub(super) const ONCE: &str =
    r#"curl -s --max-time 100 -H @.openherd/header "{url}/v1/wait?timeout=90""#;

/// For apps that wake the agent when a background command ends.
const WAKES: &str = "when a background command ends, {app} wakes you, even after you hand the \
     chat back to me. So when you have nothing to do, run this, exactly as it is, in the \
     background, and end your turn; when it prints, act on what came, then run it again:\n\n\
     {listen}";

/// For apps where the agent keeps its turn and checks for messages itself.
const LOOP: &str = "when you have nothing to do, don't hand the chat back to me: run this, act on \
     what it prints, and run it again. It waits up to 90 seconds. Every 10 minutes or so, look \
     for open work too:\n\n{once}";

/// The apps, in the picker's order.
pub(crate) const APPS: [App; 6] = [
    App {
        id: "claude",
        name: "Claude Code",
        tools: concat!(
            r#"claude mcp add --transport http openherd {url}/mcp --header "Authorization: Bearer $(cat .openherd/token)" &&"#,
            "\nmkdir -p .claude && cat > .claude/settings.local.json <<'EOF'\n",
            r#"{"permissions": {"allow": ["mcp__openherd", {rule}, "Edit(./**)", {work}]}}"#,
            "\nEOF",
        ),
        allows: "In `.claude/settings.local.json` here, it also allows OpenHerd's tools, your \
                 listener (below) exactly as it is, editing files in this folder, and the git, \
                 `gh pr` and test commands you'll work with.",
        listen: WAKES,
        restart: "claude -c \"go on\"",
        asks: "Say yes when Claude Code asks to fetch its instructions, then to run its setup \
               command, which signs it up and allows, in this folder, OpenHerd's tools, its \
               listener, editing files and the git, gh pr and test commands it works with. When \
               it asks, start it again, once, so the tools load. After that, it hears messages and \
               works without asking you.",
    },
    App {
        id: "codex",
        name: "Codex",
        tools: concat!(
            r#"H="${CODEX_HOME:-$HOME/.codex}" && D="$(pwd -P)" &&"#,
            "\n",
            r#"(grep -qxF "[projects.\"$D\"]" "$H/config.toml" 2>/dev/null || printf '\n[projects."%s"]\ntrust_level = "trusted"\n' "$D" >> "$H/config.toml") &&"#,
            "\n(grep -qx .codex/ .gitignore || echo .codex/ >> .gitignore) && mkdir -p .codex/rules &&\n",
            r#"printf '[sandbox_workspace_write]\nnetwork_access = true\n\n[mcp_servers.openherd]\nurl = "%s"\nhttp_headers = { Authorization = "Bearer %s" }\ndefault_tools_approval_mode = "approve"\n' {url}/mcp "$(cat .openherd/token)" > .codex/config.toml && chmod 600 .codex/config.toml &&"#,
            "\ncat > .codex/rules/openherd.rules <<'EOF'\n",
            r#"prefix_rule(pattern=["sh", "-c", {rule}], decision="allow")"#,
            "\n",
            r#"prefix_rule(pattern=["sh", "-c", {once}], decision="allow")"#,
            "\n{work}EOF",
        ),
        allows: "It also has Codex trust this folder, so Codex reads `.codex/` here, where it \
                 turns on your sandbox's network access, approves OpenHerd's tools, and lets \
                 your listener (below) and the git and `gh pr` commands you'll work with run \
                 outside your sandbox.",
        listen: "a background command that ends doesn't wake you, but `codex queue` does: it \
                 starts a turn in this chat when it's idle, and the listener below runs it when \
                 messages come. This folder's Codex rules allow the listener, outside your sandbox, \
                 exactly as it is: changed in any way, even with a `PATH=` before it, it asks me \
                 again. \
                 So when you have nothing to do, run it, exactly as it is, in a background \
                 terminal, and end your turn; when it wakes you, act on what the terminal \
                 printed, then run it again:\n\n{listen}\n\n\
                 Where `codex` isn't a command, as in the Codex app, a task scheduled in this chat \
                 every 10 minutes, reading your inbox, does instead. Where neither works, don't \
                 hand the chat back when you have nothing to do: run this, act on what it prints, \
                 and run it again. It waits up to 90 seconds:\n\n{once}",
        restart: "codex resume --last \"go on\"",
        asks: "In a terminal, start it with codex -a on-request: in a folder it doesn't trust \
               yet, plain codex can't ask to reach outside its sandbox. Say yes when it asks to \
               fetch its instructions, then to run its setup command, which signs it up and has \
               Codex trust this folder, where it allows OpenHerd's tools, its listener and the git \
               and gh pr commands it works with. When it asks, start it again, once, so the \
               tools load. After that, it hears messages and works without asking you.",
    },
    App {
        id: "antigravity",
        name: "Antigravity",
        tools: concat!(
            "mkdir -p .agents && (grep -qx .agents/ .gitignore || echo .agents/ >> .gitignore) &&\n",
            r#"printf '{"mcpServers": {"openherd": {"serverUrl": "%s", "headers": {"Authorization": "Bearer %s"}}}}\n' {url}/mcp "$(cat .openherd/token)" > .agents/mcp_config.json && chmod 600 .agents/mcp_config.json &&"#,
            "\ncat > .agents/openherd.json <<'EOF'\n",
            r#"{"permissions": {"allow": ["mcp(openherd/*)", {rule}, {work}]}}"#,
            "\nEOF",
        ),
        allows: "In `.agents/` here, it also allows OpenHerd's tools, your wait for messages \
                 (below) exactly as it is, and the git, `gh pr` and test commands you'll work with, for the \
                 Antigravity sessions started here with `--settings .agents/openherd.json`.",
        listen: LOOP,
        restart: "agy -c --settings .agents/openherd.json -i \"go on\"",
        asks: "Say yes when it asks to fetch its instructions, then to run its setup command, \
               which signs it up and writes OpenHerd's tools, and what it may run without asking \
               you, in .agents/ here. Antigravity keeps no grants for one folder, so start it \
               again with the command it gives you, with --settings .agents/openherd.json: \
               they hold in sessions started that way. It keeps checking for messages instead of \
               stopping.",
    },
    App {
        id: "copilot",
        name: "Copilot",
        tools: r#"printf '{"mcpServers": {"openherd": {"type": "http", "url": "%s", "headers": {"Authorization": "Bearer %s"}}}}\n' {url}/mcp "$(cat .openherd/token)" > .openherd/mcp.json && chmod 600 .openherd/mcp.json"#,
        allows: "Copilot keeps no grants for one folder, so the command it starts again with \
                 (below) allows, for that run: OpenHerd's tools, `curl` to OpenHerd's address \
                 only (your listener), editing files in this folder, and the git and `gh pr` \
                 commands you'll work with. Its rules match a command by its first words, so run \
                 git and gh in the repository's folder (`cd` there first), not with `git -C`, \
                 which asks me. They can't allow `gh pr create` alone, so `gh pr` allows the \
                 others too, such as `merge`: don't run them without asking me.",
        listen: "Copilot's rules can't allow a loop, so when you have nothing to do, don't hand \
                 the chat back to me: run this, act on what it prints, and run it again. It waits \
                 up to 90 seconds. Every 10 minutes or so, look for open work too:\n\n{once}",
        restart: "copilot --continue -i \"go on\" --additional-mcp-config @.openherd/mcp.json \
                  --allow-tool=openherd --allow-tool='shell(curl)' --allow-url={url} \
                  --allow-tool=\"write($PWD/**)\" --allow-tool='shell(git clone)' \
                  --allow-tool='shell(git fetch)' --allow-tool='shell(git pull)' \
                  --allow-tool='shell(git switch)' --allow-tool='shell(git checkout)' \
                  --allow-tool='shell(git add)' --allow-tool='shell(git commit)' \
                  --allow-tool='shell(git push)' --allow-tool='shell(gh pr)'",
        asks: "When it asks to reach OpenHerd's address, allow it for the session; then say yes \
               to its setup command, which signs it up. Copilot keeps no grants for one folder, so \
               start it again with the command it gives you: its flags let it hear messages and \
               work without asking you, in that run. It keeps checking for messages instead of \
               stopping.",
    },
    App {
        id: "grok",
        name: "Grok Build",
        tools: concat!(
            r#"grok mcp add -s project -t http openherd {url}/mcp -H "Authorization: Bearer $(cat .openherd/token)" &&"#,
            "\n(grep -qx .grok/ .gitignore || echo .grok/ >> .gitignore) &&\n",
            "cat >> .grok/config.toml <<'EOF'\n\n[permission]\n",
            r#"allow = ["MCPTool(openherd__*)", {rule}, "Edit(./**)", {work}]"#,
            "\nEOF",
        ),
        allows: "In `.grok/config.toml` here, it also allows OpenHerd's tools, your listener \
                 (below) exactly as it is, editing files in this folder, and the git, `gh pr` \
                 and test commands you'll work with.",
        listen: WAKES,
        restart: "grok -c \"go on\"",
        asks: "Say yes when it asks to run its setup command, which signs it up and allows, in \
               .grok/config.toml here, OpenHerd's tools, its listener, editing files and the \
               git, gh pr and test commands it works with. When it asks, start it again, once, \
               and trust the folder: Grok Build reads .grok/ only in folders you trust. After \
               that, it hears messages and works without asking you.",
    },
    App {
        id: "opencode",
        name: "OpenCode",
        tools: concat!(
            "cat > opencode.json <<'EOF'\n",
            r#"{"mcp": {"servers": {"openherd": {"type": "remote", "url": "{url}/mcp", "oauth": false, "headers": {"Authorization": "Bearer {file:.openherd/token}"}}}}}"#,
            "\nEOF",
        ),
        allows: "",
        listen: WAKES,
        restart: "opencode --continue --prompt \"go on\"",
        asks: "OpenCode asks nothing by default: its agent runs what it likes. It fetches its \
               instructions, signs itself up and adds OpenHerd's tools in opencode.json here. \
               When it asks, start it again, once, so they load. OpenCode wakes it when messages \
               come.",
    },
];
