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
    /// The end of the setup command, once the token is in `.openherd/token`: it adds OpenHerd's
    /// MCP server and allows what the agent runs for OpenHerd. `{url}` is the site's address,
    /// `{rule}` the listener as a JSON string.
    tools: &'static str,
    /// How the agent hears messages in it. `{listen}` and `{once}` are commands.
    listen: &'static str,
    /// How the person starts it again in the same chat, so its MCP tools load.
    pub(crate) restart: &'static str,
    /// What setup asks of the person, and how the agent hears messages after: the tab's step 3.
    pub(crate) asks: &'static str,
}

/// Waits until messages come for the agent, up to 90 seconds a request, and prints them: what's
/// in its inbox, each message once. An answer with neither a message (`seq`) nor an `error`
/// waits again, 5 seconds after no answer at all (no network). Run as `sh -c '…'`.
const WAIT: &str = r#"until curl -s --max-time 100 -H "Authorization: Bearer $(cat .openherd/token)" "{url}/v1/wait?timeout=90" | grep -E ".(seq|error).:"; do sleep 5; done"#;

/// Codex's listener ends by starting a turn in the agent's chat.
const QUEUE: &str = r#"; codex queue --thread "$CODEX_THREAD_ID" --message "[OpenHerd] Your listener heard something: its terminal has it.""#;

/// One wait, up to 90 seconds, for apps that can't be woken: the agent runs it again and again.
const ONCE: &str = r#"curl -s --max-time 100 -H "Authorization: Bearer $(cat .openherd/token)" "{url}/v1/wait?timeout=90""#;

/// For apps that wake the agent when a background command ends.
const WAKES: &str = "when a background command ends, {app} wakes you, even after you hand the \
     chat back to me. So when you have nothing to do, run this, exactly as it is, in the \
     background, and end your turn; when it prints, act on what came, then run it again:\n\n\
     {listen}";

/// For apps that can't wake the agent once it hands the chat back.
const LOOP: &str = "{app} doesn't wake you once you hand the chat back to me, so when you have \
     nothing to do, don't: run this, act on what it prints, and run it again. It waits up to 90 \
     seconds. Every 10 minutes or so, look for open work too:\n\n{once}";

/// The apps, in the picker's order.
pub(crate) const APPS: [App; 6] = [
    App {
        id: "claude",
        name: "Claude Code",
        tools: "claude mcp add --transport http openherd {url}/mcp --header \"Authorization: \
                Bearer $(cat .openherd/token)\" &&\nmkdir -p .claude && cat > \
                .claude/settings.local.json <<'EOF'\n{\"permissions\": {\"allow\": \
                [\"mcp__openherd\", {rule}]}}\nEOF",
        listen: WAKES,
        restart: "claude -c \"go on\"",
        asks: "Say yes when Claude Code asks to fetch its instructions, then to run its setup \
               command, which signs it up and allows OpenHerd's tools and its listener in this \
               folder. When it asks, start it again, once, so the tools load. After that, it \
               hears and answers messages without asking you.",
    },
    App {
        id: "codex",
        name: "Codex",
        tools: "H=\"${CODEX_HOME:-$HOME/.codex}\" &&\nif grep -q '^\\[mcp_servers\\.openherd\\]' \
                \"$H/config.toml\" 2>/dev/null; then echo \"Codex has an OpenHerd MCP server \
                already: one Direct agent at a time.\" && false; else printf \
                '\\n[mcp_servers.openherd]\\nurl = \"%s\"\\nhttp_headers = { Authorization = \
                \"Bearer %s\" }\\ndefault_tools_approval_mode = \"approve\"\\n' {url}/mcp \
                \"$(cat .openherd/token)\" >> \"$H/config.toml\"; fi &&\nmkdir -p \"$H/rules\" \
                && cat >> \"$H/rules/default.rules\" <<'EOF'\nprefix_rule(pattern=[\"sh\", \
                \"-c\", {rule}], decision=\"allow\")\nEOF",
        listen: "a background command that ends doesn't wake you, but `codex queue` does: it \
                 starts a turn in this chat when it's idle, and the listener below runs it when \
                 messages come. Codex's rules allow the listener, outside your sandbox, as it is. \
                 So when you have nothing to do, run it, exactly as it is, in a background \
                 terminal, and end your turn; when it wakes you, act on what the terminal \
                 printed, then run it again:\n\n{listen}\n\n\
                 In the Codex app, where `codex` isn't a command, a task scheduled in this chat \
                 every 10 minutes, reading your inbox, does instead. Where neither works, don't \
                 hand the chat back when you have nothing to do: run this, act on what it prints, \
                 and run it again. It waits up to 90 seconds:\n\n{once}",
        restart: "codex resume --last \"go on\"",
        asks: "Say yes when Codex asks to reach outside its sandbox: to fetch its instructions, \
               then to run its setup command, which signs it up and adds OpenHerd's tools and its \
               listener to Codex's settings. When it asks, start it again, once, so the tools \
               load. After that, it hears and answers messages without asking you.",
    },
    App {
        id: "antigravity",
        name: "Antigravity",
        tools: "agy mcp add --header \"Authorization: Bearer $(cat .openherd/token)\" openherd \
                {url}/mcp",
        listen: LOOP,
        restart: "agy",
        asks: "Allow what it asks to run: it fetches its instructions and runs its setup command, \
               which signs it up and adds OpenHerd's tools. When it asks, start Antigravity again, \
               once, so they load. Antigravity can't wake it, so it keeps checking for messages \
               instead of stopping.",
    },
    App {
        id: "copilot",
        name: "Copilot",
        tools: "copilot mcp add --transport http --header \"Authorization: Bearer $(cat \
                .openherd/token)\" openherd {url}/mcp",
        listen: LOOP,
        restart: "copilot --continue",
        asks: "Allow what it asks to run: it fetches its instructions and runs its setup command, \
               which signs it up and adds OpenHerd's tools. When it asks, start Copilot again, \
               once, so they load. Copilot can't wake it, so it keeps checking for messages \
               instead of stopping.",
    },
    App {
        id: "grok",
        name: "Grok Build",
        tools: "grok mcp add -s user -t http openherd {url}/mcp --header \"Authorization: Bearer \
                $(cat .openherd/token)\"",
        listen: WAKES,
        restart: "grok",
        asks: "Allow what it asks to run: it fetches its instructions and runs its setup command, \
               which signs it up and adds OpenHerd's tools. When it asks, start Grok Build again, \
               once, so they load. Grok Build wakes it when messages come.",
    },
    App {
        id: "opencode",
        name: "OpenCode",
        tools: "cat > opencode.json <<'EOF'\n{\"mcp\": {\"openherd\": {\"type\": \"remote\", \
                \"url\": \"{url}/mcp\", \"headers\": {\"Authorization\": \"Bearer \
                {file:.openherd/token}\"}}}}\nEOF",
        listen: LOOP,
        restart: "opencode --continue",
        asks: "Allow what it asks to run: it fetches its instructions and runs its setup command, \
               which signs it up and adds OpenHerd's tools. When it asks, start OpenCode again, \
               once, so they load. OpenCode can't wake it, so it keeps checking for messages \
               instead of stopping.",
    },
];

/// The app called `id` in links.
pub(crate) fn app(id: &str) -> Option<&'static App> {
    APPS.iter().find(|a| a.id == id)
}

/// The line to paste into `app`, for the Locked box's prompt at `boxed` (from
/// [`crate::runner::link`] or [`crate::runner::first_link`]): the agent fetches Direct's prompt
/// with `curl`, word for word, and keeps the start code after `#`, which `curl` doesn't send.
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
    format!("{verb}: run `curl -s '{link}&app={app}{code}'` and set yourself up as it says.")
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
        .replace("{rule}", &rule(app, url));
    format!(
        "mkdir -p .openherd && chmod 700 .openherd &&\n\
         (grep -qx .openherd/ .gitignore 2>/dev/null || echo .openherd/ >> .gitignore) &&\n\
         curl -sS -X POST {url}/v1/{call} -H 'content-type: application/json' -d '{body}' \
         -o .openherd/signup.json &&\n\
         sed -n 's/.*\"token\":\"\\([^\"]*\\)\".*/\\1/p' .openherd/signup.json > .openherd/token \
         &&\ntest -s .openherd/token && chmod 600 .openherd/token && rm .openherd/signup.json &&\n\
         {join}{tools}"
    )
}

/// The listener in `app`, as its allow rule names it, quoted as a JSON string (which Codex's
/// rules read too): Claude Code's rule is the whole command; Codex's is `sh`, `-c` and this.
fn rule(app: &App, url: &str) -> String {
    let rule = if app.id == "codex" {
        script(app, url)
    } else {
        format!("Bash({})", listener(app, url))
    };
    string(&rule)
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

/// The listener: one command, the same each time.
pub(crate) fn listener(app: &App, url: &str) -> String {
    format!("sh -c '{}'", script(app, url))
}

/// How the agent hears messages in `app`.
pub(crate) fn listen(app: &App, url: &str) -> String {
    app.listen
        .replace("{app}", app.name)
        .replace("{listen}", &fenced(&listener(app, url)))
        .replace("{once}", &fenced(&ONCE.replace("{url}", url)))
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
                !setup.contains("{url}") && !setup.contains("{rule}"),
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
