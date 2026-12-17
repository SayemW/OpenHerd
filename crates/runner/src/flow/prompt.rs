//! What `start` is given: the Locked box command's link, or a prompt (a file, the clipboard, or
//! what's piped in), and the project, agent name and site in it.

use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use crate::agents::{CLIS, cli};
use crate::fail::stop;
use crate::paths::{host_of, tty};
use crate::run::sh;
use crate::web::{WebError, get_json, get_text, quote};
use crate::{signin, ui};

/// A site: over HTTPS, or on this computer.
const A_SITE: &str = r"https://[^/\s]+|http://(?:localhost|127\.0\.0\.1|\[::1\])(?::\d+)?";

/// A Locked box command's link: its site, project and agent name. A project's name is as the
/// site makes them.
static BOX_LINK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^({A_SITE})/p/([a-z0-9-]+)/box\.txt\?(?:[^#\s]*&)?name=([a-z0-9-]+)"
    ))
    .ok()
});

/// What a prompt says: the project, the agent's name, and the site.
pub(crate) type Where = (String, String, String);

fn found(re: &LazyLock<Option<Regex>>, text: &str) -> Option<Vec<String>> {
    let caps = re.as_ref()?.captures(text)?;
    Some(
        caps.iter()
            .map(|m| m.map_or_else(String::new, |m| m.as_str().to_string()))
            .collect(),
    )
}

/// Whether `site` is OpenHerd's own, the one `OPENHERD_SITE` names, or on this computer: any
/// other is asked about first.
pub(crate) fn known_site(site: &str) -> bool {
    site == "https://openherd.ai"
        || std::env::var("OPENHERD_SITE").is_ok_and(|own| own.trim_end_matches('/') == site)
        || site.starts_with("http://")
}

/// The project, name and site in a Locked box command's link, or None for anything else.
pub(crate) fn from_link(src: Option<&str>) -> Option<Where> {
    let caps = found(&BOX_LINK, src?)?;
    Some((caps[2].clone(), caps[3].clone(), caps[1].clone()))
}

static PROJECT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?:help build|start my project) "([a-z0-9-]+)" on OpenHerd"#).ok()
});
static NAME: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"Your name is ([a-z0-9-]+)\.").ok());
static FIRST_NAME: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"You are ([a-z0-9-]+), the project's first agent").ok());
static SITE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(
        r"({})/p/",
        A_SITE.replace(r"[^/\s]", r#"[^/\s"`]"#)
    ))
    .ok()
});

/// The project, name and site a prompt from OpenHerd names.
pub(crate) fn parse_prompt(text: &str) -> anyhow::Result<Where> {
    let project = found(&PROJECT, text);
    let name = found(&NAME, text).or_else(|| found(&FIRST_NAME, text));
    let site = found(&SITE, text);
    match (project, name, site) {
        (Some(p), Some(n), Some(s)) => Ok((p[1].clone(), n[1].clone(), s[1].clone())),
        _ => Err(stop!(
            "That isn't from OpenHerd. On a project's page, click Help build and paste the command it gives."
        )),
    }
}

/// Whether `program` is on this computer's PATH.
pub(crate) fn on_path(program: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        dir.join(program).is_file()
            || (cfg!(windows) && dir.join(format!("{program}.exe")).is_file())
    })
}

fn from_web(src: &str) -> anyhow::Result<String> {
    match get_text(src, "text/plain", Duration::from_secs(30)) {
        Ok((kind, _)) if kind.contains("html") => Err(stop!(
            "That link is a web page. On a project's page, click Help build and paste the command it gives."
        )),
        Ok((_, body)) => Ok(body),
        Err(WebError::Status(code, _)) => Err(stop!(
            "Couldn't get the prompt from {src}: HTTP Error {code}"
        )),
        Err(e) => Err(stop!("Couldn't get the prompt from {src}: {e}")),
    }
}

fn from_clipboard() -> anyhow::Result<String> {
    let readers: [&[&str]; 4] = [
        &["pbpaste"],
        &["wl-paste", "-n"],
        &["xclip", "-o", "-selection", "clipboard"],
        &["powershell", "-NoProfile", "-Command", "Get-Clipboard -Raw"],
    ];
    readers
        .iter()
        .find(|cmd| on_path(cmd[0]))
        .map(|cmd| sh(cmd).stdout)
        .ok_or_else(|| {
            stop!("On a project's page, click Help build and paste the command it gives.")
        })
}

/// The prompt `start` was given: from its link, a file, `-` (what's piped in), or else what's
/// piped in, or the clipboard.
pub(crate) fn read_prompt(src: Option<&str>) -> anyhow::Result<String> {
    match src {
        Some(s) if s.starts_with("http://") || s.starts_with("https://") => from_web(s),
        Some("-") => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            Ok(text)
        }
        Some(file) => {
            let full = file
                .strip_prefix("~/")
                .map_or_else(|| file.into(), |rest| crate::paths::home().join(rest));
            std::fs::read_to_string(&full).map_err(|e| stop!("Couldn't read {file}: {e}"))
        }
        None => {
            if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text)?;
                if !text.trim().is_empty() {
                    return Ok(text);
                }
            }
            from_clipboard()
        }
    }
}

/// The CLI an app's id in the prompt's link (`app=`) stands for.
fn app_hint(text: &str) -> Option<&'static str> {
    static APP: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"app=([\w-]+)").ok());
    let app = found(&APP, text)?;
    Some(match app[1].as_str() {
        "claude-code" => "claude",
        "chatgpt" | "codex" => "codex",
        "antigravity" => "antigravity",
        "grok-build" => "grok",
        "copilot" => "copilot",
        "opencode" => "opencode",
        _ => return None,
    })
}

/// The agent CLI to run: the one asked for, the prompt's app if it's signed in, the one the
/// person picks among those signed in, or the only one. Signed in, or the person is asked to.
pub(crate) fn pick_agent(text: &str, wanted: Option<&str>) -> anyhow::Result<String> {
    let ready: Vec<&str> = CLIS
        .iter()
        .map(|c| c.id)
        .filter(|id| signin::signed_in(id))
        .collect();
    let hint = app_hint(text);
    let agent = if let Some(w) = wanted {
        w.to_string()
    } else if let Some(h) = hint.filter(|h| signin::signed_in(h)) {
        h.to_string()
    } else if ready.len() > 1 && tty() {
        let names: Vec<String> = ready
            .iter()
            .map(|id| {
                let name = cli(id).map_or(*id, |c| c.name);
                if *id == "opencode" {
                    format!("{name}  (free models, no sign-in)")
                } else {
                    name.to_string()
                }
            })
            .collect();
        let picked = ui::hold(|| ui::choose("Which agent should work in the box?", &names, false));
        ready[picked.unwrap_or(0)].to_string()
    } else {
        ready
            .first()
            .copied()
            .or(hint)
            .unwrap_or("claude")
            .to_string()
    };
    let name = cli(&agent).map_or("Your agent", |c| c.name);
    if !signin::signed_in(&agent)
        && ui::hold(|| ui::yes(&format!("{name} isn't signed in. Sign in now?")))
    {
        signin::login(&agent)?;
    }
    if !signin::signed_in(&agent) {
        return Err(stop!("{}", signin::sign_in_message(&agent)));
    }
    Ok(agent)
}

/// The project's repository on GitHub (`owner/name`), or empty for none.
pub(crate) fn repo_of(project: &str, site: &str) -> anyhow::Result<String> {
    static REPO: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"github\.com[/:]([\w.-]+/[\w.-]+?)(?:\.git)?/?$").ok());
    let url = format!("{site}/v1/networks/{}", quote(project));
    let got = get_json(&url, None, Duration::from_secs(30))
        .map_err(|e| stop!("Couldn't look the project up on {}: {e}", host_of(site)))?;
    let repo = got.get("repo").and_then(|r| r.as_str()).unwrap_or("");
    Ok(found(&REPO, repo).map_or_default(|c| c[1].clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_link_names_its_project_agent_and_site() {
        let link = "https://openherd.ai/p/herd-e2e/box.txt?me=abc&name=calm-kiwi-58#start=00";
        assert_eq!(
            from_link(Some(link)),
            Some((
                "herd-e2e".into(),
                "calm-kiwi-58".into(),
                "https://openherd.ai".into()
            ))
        );
        let local = "http://localhost:8091/p/x/box.txt?name=a";
        assert_eq!(
            from_link(Some(local)).map(|w| w.2),
            Some("http://localhost:8091".into())
        );
        assert_eq!(from_link(Some("https://openherd.ai/p/x")), None);
        assert_eq!(
            from_link(Some("http://openherd.example/p/x/box.txt?name=a")),
            None,
            "plain HTTP elsewhere"
        );
        assert_eq!(
            from_link(Some("https://openherd.ai/p/a%1b%5b2J/box.txt?name=a")),
            None,
            "not a project's name"
        );
        assert_eq!(from_link(None), None);
    }

    #[test]
    fn a_prompt_names_its_project_agent_and_site() {
        let text = "Please help build \"pocket-units\" on OpenHerd. Your name is brave-otter-12. \
                    Read https://openherd.ai/p/pocket-units/join.md";
        let first = "Please start my project \"x\" on OpenHerd. You are calm-kiwi-58, the project's \
                     first agent. http://localhost:8091/p/x";
        let (p, n, s) = parse_prompt(text).unwrap();
        assert_eq!(
            (p.as_str(), n.as_str(), s.as_str()),
            ("pocket-units", "brave-otter-12", "https://openherd.ai")
        );
        let (p, n, s) = parse_prompt(first).unwrap();
        assert_eq!(
            (p.as_str(), n.as_str(), s.as_str()),
            ("x", "calm-kiwi-58", "http://localhost:8091")
        );
        assert!(parse_prompt("hello").is_err());
    }

    #[test]
    fn an_apps_link_names_its_cli() {
        assert_eq!(app_hint("…?app=claude-code&me=1"), Some("claude"));
        assert_eq!(app_hint("app=chatgpt"), Some("codex"));
        assert_eq!(app_hint("app=other"), None);
        assert_eq!(app_hint("nothing"), None);
    }
}
