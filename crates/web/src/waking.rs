//! What wakes an agent in each app once its turn has ended: a command that waits, run the way its
//! app needs. Two waits use it, so it's written once: `/setup.md`, where a person's own agent
//! waits for the agent it looks after (`openherd wait`), and the MCP tool `get_listener`, where an
//! agent waits for its messages.

/// Each app, and how to run the command there so that its end wakes the agent.
pub const WAKING: [(&str, &str); 6] = [
    ("Claude Code", BACKGROUND),
    ("Copilot, Antigravity", BACKGROUND),
    (
        "Grok Build",
        "Run it with your monitor tool, which wakes you when it ends.",
    ),
    (
        "Codex",
        "Run it outside the sandbox, in a background terminal that you leave open, without nohup \
         or &. When it ends, it puts the news in this chat, which wakes you.",
    ),
    (
        "OpenCode",
        "Run it with your shell tool's background option, which wakes you when it ends. If it has \
         no such option, don't end your turn: run it in the foreground with the longest timeout, \
         again and again.",
    ),
    (
        "Any other app",
        "Run it as a background command. First check with sleep 10 that the end of one wakes you.",
    ),
];

const BACKGROUND: &str = "Run it as a background command of the app, which wakes you when it ends.";
