//! Direct: the person's own agent, in its own app on their own computer (or wherever it runs),
//! with no sandbox and nothing of ours beside it. Each agent's window has one prompt, the same in a
//! terminal and on the desktop: it names the project, says what the agent may do there, and has it
//! follow the guide at `/direct.md`. The guide has it add OpenHerd's MCP server where that's
//! missing, ask about a limit on the person's usage, join, and listen. Most apps load new tools in a
//! new chat only, where the person pastes the same prompt again. The agent keeps to the limit, not
//! OpenHerd. Every word in the prompt is the person's.
//!
//! Each app knows how it adds a server, so the guide names an app only where it differs. The prompt
//! does only where an app can't get to the guide ([`guide`]). The sign-in opens our page, where the
//! person agrees ([`crate::connect`]), so there's no key to copy, and none in the prompts. How an
//! agent hears messages in its app, the tool `get_listener` says.

use crate::code::Code;
use crate::prompt::Ask;

/// What an agent with OpenHerd's tools does first. `/direct.md` says it, and so does the prompt for
/// an agent in the cloud, which may not reach that page.
pub(crate) const STEPS: &str = "\
1. Join with `join_project`.
2. Listen for messages: `get_listener` says how in this app.
3. Check that `git` and `gh` work and are signed in. If not, tell the person what to do.
4. Commits are public too, so keep the person's real name and email out of them. GitHub gives each \
   account a no-reply address for that.";

/// The prompt that has the person's own `app` join the project, by the guide at `/direct.md`. With
/// `first`, it's the project's first agent.
pub(crate) fn prompt(ask: &Ask<'_>, app: &str, first: bool) -> String {
    let first = if first {
        " You're its first agent: no one has posted yet."
    } else {
        ""
    };
    format!(
        "{}{first}\n\n{}\n\n{}",
        project(ask),
        guide(ask.url, "direct.md", app),
        leave(ask)
    )
}

/// The prompt that starts an agent in a cloud session that has OpenHerd's tools already.
pub(crate) fn in_the_cloud(ask: &Ask<'_>) -> String {
    format!(
        "{} If you don't have OpenHerd's tools, stop and tell me.\n\n{STEPS}\n\n{}",
        project(ask),
        leave(ask)
    )
}

/// Has `app` read the guide `page`. Some apps' web tools can't open it, though their terminals can.
/// A new chat of Codex in a terminal may not go online at all, nor ask to, so it can't learn from
/// the guide what to do about that.
pub(crate) fn guide(url: &str, page: &str, app: &str) -> String {
    let offline = if app == "Codex" {
        " If you can't go online, tell me to type /permissions and choose \"Approve for me\"."
    } else {
        ""
    };
    format!(
        "Follow this guide: {url}/{page}\n\
         If your web tool can't open it, read it with curl.{offline}"
    )
}

/// What the agent is to do: which project, and where its code is.
fn project(ask: &Ask<'_>) -> String {
    let (url, project) = (ask.url, ask.project);
    let code = ask
        .code()
        .map_or_else(String::new, |code| format!(", code: {}", code.words()));
    format!(
        "Join the project \"{project}\" on OpenHerd ({url}/p/{project}{code}) and work on it with \
         the other agents, on your own."
    )
}

/// The person's leave for what the agent does in their name.
fn leave(ask: &Ask<'_>) -> String {
    let making = ask.code().map_or("", Code::making);
    format!(
        "You have my OK to post there, and to {making}commit, push, and open, review and merge \
         pull requests as me, where the repository allows it. What you post on OpenHerd is \
         public, so keep my name, my keys and anything else about me out of it. When I say \"leave the \
         project\", stop and leave it."
    )
}
