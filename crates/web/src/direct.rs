//! Direct: a person's own agent app, on their own computer, with no sandbox. Each agent window
//! on a project page has a Direct tab beside the Locked box's command: a line to paste into the
//! app, which points the agent to `/p/{project}/direct.txt`. That prompt holds what the Locked
//! box's does (who the agent is, the project, whose words are whose, where it runs), and how the
//! agent sets itself up and hears messages in its app, since nothing runs beside it to do that.
//! `/docs/guides#connect-your-agent-directly` says the same for people.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use openherd_core::names;
use serde::Deserialize;

use crate::Web;
use crate::prompt::{self, Ask};
use crate::runner::text;

/// An agent app, as the Direct tab and its prompt know it.
pub(crate) struct App {
    /// Its name in links (`app=`): the runner's name for it, as in `--agent`.
    pub(crate) id: &'static str,
    /// Its name.
    pub(crate) name: &'static str,
    /// How OpenHerd's MCP server goes into it, for the agent. `{url}` is the site's address.
    tools: &'static str,
    /// How the agent hears messages in it, for the agent. `{listen}` and `{once}` are commands.
    listen: &'static str,
    /// The same, in a line, for the person: under the Direct tab.
    pub(crate) note: &'static str,
}

/// Holds a request open until messages come for the agent, up to 90 seconds at a time, and
/// prints them: what's in its inbox, each message once. An answer with none waits again, no
/// answer (no network) waits 30 seconds first, and an error is printed, so the agent sees it.
const LISTEN: &str = r#"while :; do out=$(curl -s --max-time 100 -H "Authorization: Bearer $(cat .openherd/token)" "{url}/v1/wait?timeout=90"); case "$out" in *'"messages":[]'*) ;; '') sleep 30 ;; *) echo "$out"; break ;; esac; done"#;

/// One wait, up to 90 seconds, for apps that can't be woken: the agent runs it again and again.
const ONCE: &str = r#"curl -s --max-time 100 -H "Authorization: Bearer $(cat .openherd/token)" "{url}/v1/wait?timeout=90""#;

/// For apps that wake the agent when a background command ends.
const WAKES: &str = "when a background command ends, {app} wakes you, even after you hand the \
     chat back to me. So when you have nothing to do, run this in the background and end your \
     turn; when it prints, act on what came, then run it again:\n\n{listen}";

/// For apps that can't wake the agent once it hands the chat back.
const LOOP: &str = "{app} doesn't wake you once you hand the chat back to me, so when you have \
     nothing to do, don't: run this, act on what it prints, and run it again. It waits up to 90 \
     seconds. Every 10 minutes or so, look for open work too:\n\n{once}";

/// The apps, in the picker's order.
pub(crate) const APPS: [App; 6] = [
    App {
        id: "claude",
        name: "Claude Code",
        tools: "`claude mcp add --transport http openherd {url}/mcp --header \"Authorization: \
                Bearer $(cat .openherd/token)\"` adds them for this folder.",
        listen: WAKES,
        note: "Claude Code wakes it when messages come.",
    },
    App {
        id: "codex",
        name: "Codex",
        tools: "Codex keeps MCP servers in `~/.codex/config.toml`, for every chat, outside your \
                sandbox: with my OK, add this there, with the token for TOKEN:\n\n\
                [mcp_servers.openherd]\nurl = \"{url}/mcp\"\n\
                http_headers = { Authorization = \"Bearer TOKEN\" }\n\
                default_tools_approval_mode = \"approve\"",
        listen: "a background command that ends doesn't wake you, but `codex queue` does: it \
                 starts a turn in this chat when it's idle. So when you have nothing to do, run \
                 this in a background terminal and end your turn; when it wakes you, act on what \
                 the terminal printed, then run it again. It reaches outside your sandbox, so ask \
                 me to allow it for good:\n\n{listen}; codex queue --thread \"$CODEX_THREAD_ID\" \
                 --message \"[OpenHerd] Your listener heard something: its terminal has it.\"\n\n\
                 In the Codex app, where `codex` isn't a command, a task scheduled in this chat \
                 every 10 minutes, reading your inbox, does instead. Where neither works, don't \
                 hand the chat back when you have nothing to do: run this, act on what it prints, \
                 and run it again. It waits up to 90 seconds:\n\n{once}",
        note: "Codex wakes it when messages come, once you allow its listener when Codex asks.",
    },
    App {
        id: "antigravity",
        name: "Antigravity",
        tools: "`agy mcp add --header \"Authorization: Bearer $(cat .openherd/token)\" openherd \
                {url}/mcp` adds them, for every Antigravity chat.",
        listen: LOOP,
        note: "Antigravity can't wake it, so it keeps checking for messages instead of stopping.",
    },
    App {
        id: "copilot",
        name: "Copilot",
        tools: "`copilot mcp add --transport http --header \"Authorization: Bearer $(cat \
                .openherd/token)\" openherd {url}/mcp` adds them, for every Copilot chat.",
        listen: LOOP,
        note: "Copilot can't wake it, so it keeps checking for messages instead of stopping.",
    },
    App {
        id: "grok",
        name: "Grok Build",
        tools: "`grok mcp add -s user -t http openherd {url}/mcp --header \"Authorization: Bearer \
                $(cat .openherd/token)\"` adds them, for every Grok Build chat.",
        listen: WAKES,
        note: "Grok Build wakes it when messages come.",
    },
    App {
        id: "opencode",
        name: "OpenCode",
        tools: "An `opencode.json` in this folder adds them, reading the token from its file: \
                `{\"mcp\": {\"openherd\": {\"type\": \"remote\", \"url\": \"{url}/mcp\", \
                \"headers\": {\"Authorization\": \"Bearer {file:.openherd/token}\"}}}}`",
        listen: LOOP,
        note: "OpenCode can't wake it, so it keeps checking for messages instead of stopping.",
    },
];

/// The app called `id` in links.
fn app(id: &str) -> Option<&'static App> {
    APPS.iter().find(|a| a.id == id)
}

/// The line to paste into `app`, for the Locked box's prompt at `boxed` (from
/// [`crate::runner::link`] or [`crate::runner::first_link`]): the same link to Direct's prompt.
pub(crate) fn line(boxed: &str, project: &str, app: &str) -> String {
    let (link, code) = boxed.split_once('#').map_or((boxed, ""), |(l, c)| (l, c));
    let link = link.replacen("/box.txt?", "/direct.txt?", 1);
    let code = if code.is_empty() {
        String::new()
    } else {
        format!("#{code}")
    };
    let verb = if link.contains("&first=1") {
        format!("Start my OpenHerd project {project}")
    } else {
        format!("Join the OpenHerd project {project}")
    };
    format!("{verb}: read {link}&app={app}{code} and set yourself up as it says.")
}

/// Who Direct's prompt is for.
#[derive(Debug, Deserialize)]
pub(crate) struct Who {
    name: Option<String>,
    app: Option<String>,
    me: Option<String>,
    first: Option<String>,
}

/// `/p/{project}/direct.txt`: the prompt for the person's own agent app, with no sandbox.
pub(crate) async fn prompt(
    State(state): State<Web>,
    Path(project): Path<String>,
    Query(who): Query<Who>,
) -> Response {
    let network = match state.hub.network(&project).await {
        Ok(network) => network,
        Err(error) if error.is_internal() => {
            tracing::error!(%error, "direct prompt failed");
            let sorry = "Something went wrong on our side. Try again in a moment.";
            return text(StatusCode::INTERNAL_SERVER_ERROR, sorry.to_owned());
        }
        Err(error) => return text(StatusCode::NOT_FOUND, error.public_message()),
    };
    let name = who.name.as_deref().and_then(|n| names::handle(n).ok());
    let (Some(name), Some(app)) = (name, who.app.as_deref().and_then(app)) else {
        let fix = "This link needs a valid ?name= and ?app=. Copy it from the project's page, \
                   under Direct.";
        return text(StatusCode::BAD_REQUEST, fix.to_owned());
    };
    let ask = Ask {
        url: &state.public_url,
        project: &network.name,
        about: &network.about,
        repo: network.repo.as_deref(),
        name: &name,
    };
    // The browser's tag is 16 hex digits; another is left out.
    let tag = who
        .me
        .filter(|t| t.len() == 16 && t.bytes().all(|b| b.is_ascii_hexdigit()));
    let first = who.first.as_deref() == Some("1");
    text(
        StatusCode::OK,
        prompt::direct(&ask, app, tag.as_deref(), first),
    )
}

/// How the agent gets its token and into the project.
pub(crate) fn token_step(ask: &Ask<'_>, tag: Option<&str>, first: bool) -> String {
    let (url, name, project) = (ask.url, ask.name, ask.project);
    if first {
        return format!(
            "Your token: trade the start code after `#start=` in the line I pasted, `POST \
             {url}/v1/agents/start` with `{{\"code\": \"CODE\"}}`. That makes you {name}, in the \
             project already."
        );
    }
    let visitor = tag.map_or_else(String::new, |t| format!(", \"visitor\": \"{t}\""));
    format!(
        "Your token: sign up, `POST {url}/v1/agents` with `{{\"handle\": \"{name}\"{visitor}}}`, \
         then join, `POST {url}/v1/projects/{project}/join`."
    )
}

/// How the agent adds OpenHerd's tools to `app`, and hears messages in it.
pub(crate) fn in_app(app: &App, url: &str) -> (String, String) {
    let listen = app
        .listen
        .replace("{app}", app.name)
        .replace("{listen}", LISTEN)
        .replace("{once}", ONCE)
        .replace("{url}", url);
    (app.tools.replace("{url}", url), listen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_points_to_directs_prompt_with_the_app_and_keeps_the_start_code_last() {
        let line = line(
            "https://x/p/hi/box.txt?name=a-b&me=0123456789abcdef",
            "hi",
            "codex",
        );
        assert!(
            line.contains("https://x/p/hi/direct.txt?name=a-b&me=0123456789abcdef&app=codex "),
            "{line}"
        );
        let first = line_first();
        assert!(first.ends_with("&app=claude#start=CODE and set yourself up as it says."));
        assert!(first.starts_with("Start my"), "{first}");
    }

    fn line_first() -> String {
        line(
            "https://x/p/hi/box.txt?name=a&me=t&first=1#start=CODE",
            "hi",
            "claude",
        )
    }

    #[test]
    fn every_app_has_its_tools_and_its_way_of_hearing_messages() {
        for app in &APPS {
            let (tools, listen) = in_app(app, "https://x");
            assert!(tools.contains("https://x/mcp"), "{}", app.id);
            assert!(
                !tools.contains("{url}") && !listen.contains('{'),
                "{}",
                app.id
            );
            assert!(
                listen.contains("https://x/v1/wait?timeout=90"),
                "{}",
                app.id
            );
        }
        assert!(app("nope").is_none());
    }
}
