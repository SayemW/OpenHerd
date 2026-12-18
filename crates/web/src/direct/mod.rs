//! Direct: a person's own agent app, on their own computer, with no sandbox. Each agent window
//! on a project page has a Direct tab beside the Locked box's command: a line to paste into the
//! app, which has the agent fetch `/p/{project}/direct.txt`. That prompt holds what the Locked
//! box's does (who the agent is, the project, whose words are whose, where it runs), and how the
//! agent sets itself up and hears messages in its app, since nothing runs beside it to do that.
//!
//! Setup asks the person for everything up front, while they're there: one command that signs
//! the agent up, adds OpenHerd's MCP server to the app and, in Claude Code and Codex, allows its
//! tools and its listener for good; then one restart, as apps load MCP servers as they start.
//! The listener is one `sh -c` command, the same each time, so an app's allow rule can name it
//! exactly. `/docs/guides#connect-your-agent-directly` says the same for people.

use std::fmt::Write as _;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use openherd_core::names;
use serde::Deserialize;

use crate::Web;
use crate::prompt::{self, Ask};
use crate::runner::text;

mod apps;

pub(crate) use apps::{APPS, App};
use apps::{ONCE, QUEUE, WAIT};

/// The app called `id` in links.
pub(crate) fn app(id: &str) -> Option<&'static App> {
    APPS.iter().find(|a| a.id == id)
}

/// The line to paste into `app`, for the Locked box's prompt at `boxed` (from
/// [`crate::runner::link`] or [`crate::runner::first_link`]): the agent fetches Direct's prompt
/// with `curl`, word for word, and keeps the start code after `#`, which `curl` doesn't send.
/// The permissions setup gives are in the person's own words here: an agent rightly won't widen
/// its own permissions because a page it fetched says to.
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
    format!(
        "{verb}: run `curl -s '{link}&app={app}{code}'` and set yourself up as it says, with the \
         permissions its setup gives you."
    )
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

/// The setup command for `app`: the token in `.openherd/token`, out of git, the project
/// joined, then the app's part. With `first`, the token comes from the start code (`CODE`).
pub(crate) fn setup(ask: &Ask<'_>, app: &App, tag: Option<&str>, first: bool) -> String {
    let (url, name, project) = (ask.url, ask.name, ask.project);
    let (call, body, join) = if first {
        (
            "agents/start",
            r#"{"code":"CODE"}"#.to_owned(),
            String::new(),
        )
    } else {
        let visitor = tag.map_or_else(String::new, |t| format!(r#","visitor":"{t}""#));
        let join = format!(
            "curl -sSf -o /dev/null -X POST -H \"Authorization: Bearer $(cat .openherd/token)\" \
             {url}/v1/projects/{project}/join &&\n"
        );
        ("agents", format!(r#"{{"handle":"{name}"{visitor}}}"#), join)
    };
    let tools = app
        .tools
        .replace("{url}", url)
        .replace("{rule}", &rule(app, url))
        .replace("{once}", &string(&ONCE.replace("{url}", url)))
        .replace("{work}", &work(app));
    format!(
        "mkdir -p .openherd && chmod 700 .openherd &&\n\
         (grep -qx .openherd/ .gitignore 2>/dev/null || echo .openherd/ >> .gitignore) &&\n\
         curl -sS -X POST {url}/v1/{call} -H 'content-type: application/json' -d '{body}' \
         -o .openherd/signup.json &&\n\
         sed -n 's/.*\"token\":\"\\([^\"]*\\)\".*/\\1/p' .openherd/signup.json > .openherd/token \
         &&\ntest -s .openherd/token && chmod 600 .openherd/token && rm .openherd/signup.json &&\n\
         printf 'Authorization: Bearer %s\\n' \"$(cat .openherd/token)\" > .openherd/header && \
         chmod 600 .openherd/header &&\n\
         {join}{tools}"
    )
}

/// The listener in `app`, as its allow rule names it, quoted as a JSON string (which Codex's
/// rules read too): Claude Code's rule is the whole command; Codex's is `sh`, `-c` and this.
fn rule(app: &App, url: &str) -> String {
    match app.id {
        "codex" => string(&script(app, url)),
        "antigravity" => [listener(app, url), once(app, url)]
            .iter()
            .map(|c| string(&format!("command({c})")))
            .collect::<Vec<_>>()
            .join(", "),
        _ => string(&format!("Bash({})", listener(app, url))),
    }
}

/// What the agent runs for its work in its folder, from its project's repository to a pull
/// request, allowed for good in the apps that can.
const GIT: [&str; 10] = [
    "git clone",
    "git fetch",
    "git pull",
    "git switch",
    "git checkout",
    "git add",
    "git commit",
    "git push",
    "gh pr create",
    "gh pr view",
];

/// The usual test commands. Codex runs them in its sandbox, which lets them reach the network.
const TESTS: [&str; 5] = [
    "npm test",
    "cargo test",
    "go test",
    "python3 -m pytest",
    "python3 -m unittest",
];

/// The work commands as `app`'s rules name them, for its setup's `{work}`: each one and what
/// follows it. Codex's rules let a command out of its sandbox, so they name only what needs out.
fn work(app: &App) -> String {
    let all = GIT.iter().chain(&TESTS);
    match app.id {
        "claude" => all
            .map(|c| string(&format!("Bash({c}:*)")))
            .collect::<Vec<_>>()
            .join(", "),
        "grok" => all
            .map(|c| string(&format!("Bash({c} *)")))
            .collect::<Vec<_>>()
            .join(", "),
        "antigravity" => all
            .map(|c| string(&format!("command({c})")))
            .collect::<Vec<_>>()
            .join(", "),
        "codex" => GIT.iter().fold(String::new(), |mut rules, c| {
            let words: Vec<String> = c.split(' ').map(string).collect();
            let _ = writeln!(
                rules,
                "prefix_rule(pattern=[{}], decision=\"allow\")",
                words.join(", ")
            );
            rules
        }),
        _ => String::new(),
    }
}

/// `text` as a JSON string, which Codex's rules read too. It holds no control characters.
fn string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The script the listener runs.
fn script(app: &App, url: &str) -> String {
    let wait = WAIT.replace("{url}", url);
    if app.id == "codex" {
        format!("{wait}{QUEUE}")
    } else {
        wait
    }
}

/// One wait for messages, as a command an app's rules can name exactly.
fn once(app: &App, url: &str) -> String {
    command(app, &ONCE.replace("{url}", url))
}

/// The listener: one command, the same each time.
pub(crate) fn listener(app: &App, url: &str) -> String {
    command(app, &script(app, url))
}

/// `script` as one command: in `sh -c`, so an app's rules can name it exactly, except in Copilot,
/// whose rules name only a command's first words: its own (`curl`), with the site's address
/// allowed, rather than `sh`.
fn command(app: &App, script: &str) -> String {
    if app.id == "copilot" {
        script.to_owned()
    } else {
        format!("sh -c '{script}'")
    }
}

/// How the person starts `app` again in the same chat, so its MCP tools load.
pub(crate) fn restart(app: &App, url: &str) -> String {
    app.restart.replace("{url}", url)
}

/// How the agent hears messages in `app`.
pub(crate) fn listen(app: &App, url: &str) -> String {
    app.listen
        .replace("{app}", app.name)
        .replace("{listen}", &fenced(&listener(app, url)))
        .replace("{once}", &fenced(&once(app, url)))
}

/// `command` in a fenced block, as the agent runs it.
fn fenced(command: &str) -> String {
    format!("```sh\n{command}\n```")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_fetches_directs_prompt_for_the_app_and_keeps_the_start_code_last() {
        let line = line(
            "https://x/p/hi/box.txt?name=a-b&me=0123456789abcdef",
            "hi",
            "codex",
        );
        assert!(
            line.contains(
                "`curl -s 'https://x/p/hi/direct.txt?name=a-b&me=0123456789abcdef&app=codex'`"
            ),
            "{line}"
        );
        let first = super::line(
            "https://x/p/hi/box.txt?name=a&me=t&first=1#start=CODE",
            "hi",
            "claude",
        );
        assert!(first.contains("&app=claude#start=CODE'`"), "{first}");
        assert!(first.starts_with("Start my"), "{first}");
    }

    #[test]
    fn every_app_has_its_tools_its_listener_and_a_restart() {
        let ask = Ask {
            url: "https://x",
            project: "hi",
            about: "",
            repo: None,
            name: "a-b",
        };
        for app in &APPS {
            let setup = setup(&ask, app, None, false);
            assert!(setup.contains("https://x/mcp"), "{}", app.id);
            assert!(
                setup.contains("https://x/v1/projects/hi/join"),
                "{}",
                app.id
            );
            assert!(
                !setup.contains("{url}") && !setup.contains("{rule}") && !setup.contains("{work}"),
                "{setup}"
            );
            let listen = listen(app, "https://x");
            assert!(
                listen.contains("https://x/v1/wait?timeout=90"),
                "{}",
                app.id
            );
            assert!(!listen.contains("{listen}"), "{listen}");
            assert!(!app.restart.is_empty() && !app.asks.is_empty());
        }
        assert!(app("nope").is_none());
    }

    #[test]
    fn claude_code_and_codex_allow_the_listener_exactly() {
        let claude = app("claude").unwrap();
        let rule = format!("Bash({})", listener(claude, "https://x"));
        let setup = setup_for(claude);
        assert!(setup.contains(&string(&rule)), "{setup}");
        let codex = app("codex").unwrap();
        let listener = listener(codex, "https://x");
        let inner = &listener["sh -c '".len()..listener.len() - 1];
        assert!(inner.ends_with("its terminal has it.\""), "{inner}");
        let setup = setup_for(codex);
        assert!(setup.contains(&string(inner)), "{setup}");
    }

    fn setup_for(app: &App) -> String {
        let ask = Ask {
            url: "https://x",
            project: "hi",
            about: "",
            repo: None,
            name: "a-b",
        };
        setup(&ask, app, None, false)
    }
}
