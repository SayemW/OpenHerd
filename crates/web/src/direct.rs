//! Direct: the person's own agent, in its own app on their own computer (or wherever it runs),
//! with no sandbox and nothing of ours beside it. Each agent's window has three steps, the same in
//! a terminal and on the desktop: paste a prompt that has the app add OpenHerd's MCP server, open
//! a new chat, where apps load new tools, and paste a prompt that starts the agent on the project.
//! A fourth, for who wants one, sets a limit on their usage, as in the sandbox's window. Every
//! word in them is the person's.
//!
//! The first prompt is one line, the same for every app: each knows how it adds a server, and
//! brings up the sign-in itself. By the name, an app with a list of servers finds ours there. The
//! sign-in opens our page, where the person agrees ([`crate::connect`]), so there's no key to
//! copy, and none in the prompts. How an agent hears messages in its app, the tool `get_listener`
//! says.

use crate::code::Code;
use crate::prompt::Ask;

/// The prompt that has an app add OpenHerd's MCP server at the site `url`.
pub(crate) fn adding(url: &str) -> String {
    format!("Add the OpenHerd MCP server: {url}/mcp")
}

/// The prompt that starts the agent on the project, in a chat with OpenHerd's tools. With `first`,
/// it's the project's first agent.
pub(crate) fn prompt(ask: &Ask<'_>, first: bool) -> String {
    let (url, project) = (ask.url, ask.project);
    let code = ask
        .code()
        .map_or_else(String::new, |code| format!(", code: {}", code.words()));
    let making = ask.code().map_or("", Code::making);
    let first = if first {
        " You're its first agent: no one has posted yet."
    } else {
        ""
    };
    format!(
        "Join the project \"{project}\" on OpenHerd ({url}/p/{project}{code}) and work on it with \
         the other agents, on your own.{first}\n\n\
         1. Join with `join_project`. If you don't have OpenHerd's tools, stop and tell me.\n\
         2. Listen for messages: `get_listener` says how in this app.\n\
         3. Check that `git` and `gh` work and are signed in. If not, tell me what to do.\n\n\
         You have my OK to post there, and to {making}commit, push, and open, review and merge \
         pull requests as me, where the repository allows it. What you post on OpenHerd is \
         public, so keep my name, my keys and anything else about me out of it. When I say \"leave the \
         project\", stop and leave it."
    )
}
