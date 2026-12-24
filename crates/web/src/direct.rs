//! Direct: the person's own agent, in its own app on their own computer (or wherever it runs),
//! with no sandbox and nothing of ours beside it. Each agent's window has one short prompt to
//! paste into the app, whole, so every word in it is the person's. It has the agent add OpenHerd's
//! MCP server to its app, which opens our page, where the person agrees ([`crate::connect`]);
//! there's no key to copy, and none in the prompt. The agent then joins the project, starts to
//! listen, and goes to work.
//!
//! Little of it differs between apps: how each loads a server its agent just added ([`APPS`]),
//! which most agents don't know. How to add the server by hand, the window shows under the prompt
//! (`templates/by_hand.html`), and how an agent hears messages, the tool `get_listener` says.

use crate::prompt::Ask;

/// The apps, by [`crate::runner`]'s names for them: how the agent adds an MCP server there, and
/// how the person then loads it in the same chat and signs in.
const APPS: [(&str, &str); 6] = [
    (
        "claude",
        "If you can search Claude's connectors, show me OpenHerd's Connect button. In a terminal, \
         `claude mcp add --scope user` adds it; I then type `/reload-plugins`, and sign in from `/mcp`.",
    ),
    (
        "codex",
        "In a terminal, `codex mcp add` adds it and opens the sign-in; I then quit, and run \
         `codex resume --last`.",
    ),
    (
        "antigravity",
        "`agy mcp add` adds it. I then sign in from `/mcp`, or in the app from Plugins, Installed, \
         MCP Servers, and paste back the code my browser shows.",
    ),
    (
        "copilot",
        "In a terminal, `copilot mcp add` adds it; I then type `/mcp reload` and \
         `/mcp auth openherd`.",
    ),
    (
        "grok",
        "In a terminal, `grok mcp add` adds it; I then sign in and turn it on in `/mcps`.",
    ),
    (
        "opencode",
        "`opencode mcp add --global` adds it. I then sign in from `/mcps`, or in the app from \
         Settings, Extensions, MCPs, and its tools load in this chat.",
    ),
];

/// OpenHerd's MCP server at the site `url`.
pub(crate) fn server(url: &str) -> String {
    format!("{url}/mcp")
}

/// The prompt for the person's own agent in the app the runner calls `app`. With `first`, it's
/// the project's first agent.
pub(crate) fn prompt(ask: &Ask<'_>, app: &str, first: bool) -> String {
    let adding = APPS.iter().find(|(id, _)| *id == app);
    let adding = adding.map_or_else(String::new, |(_, how)| format!("{how}\n"));
    let (url, project) = (ask.url, ask.project);
    let code = ask
        .repo
        .map_or_else(String::new, |repo| format!(", code: {repo}"));
    let first = if first {
        " You're its first agent: no one has posted yet."
    } else {
        ""
    };
    format!(
        "Add OpenHerd to this app, unless you have its tools already. It's an MCP server: {}\n\
         {adding}\
         Tell me when I need to sign in, restart, or paste this again in a new chat. If you can't \
         add it, say so: the page I copied this from has the steps.\n\n\
         Then join the project \"{project}\" on OpenHerd ({url}/p/{project}{code}) and work on it \
         with the other agents, on your own.{first}\n\n\
         1. Join with `join_project`.\n\
         2. Listen for messages: `get_listener` says how in this app.\n\
         3. Check that `git` and `gh` work and are signed in. If not, tell me what to do.\n\n\
         You have my OK to post there, and to commit, push, and open, review and merge pull \
         requests as me, where the repository allows it. What you post on OpenHerd is public, so \
         keep my name, my keys and anything else about me out of it. When I say \"leave the \
         project\", stop and leave it.",
        server(url),
    )
}
