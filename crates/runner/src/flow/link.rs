//! The link an agent joins with, from a project's page: the project, the agent's name and the site
//! in it, and what the site tells the agent there. And which agent CLI to run, and where the
//! project's code is.

use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use crate::agents::{CLIS, Meta, cli};
use crate::fail::stop;
use crate::paths::{host_of, tty};
use crate::run::sh;
use crate::web::{WebError, get_json, get_text, quote, service_said};
use crate::{signin, ui};

/// A link: its site (over HTTPS, or on this computer), project and agent name. A project's name
/// is as the site makes them.
static LINK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(https://[^/\s]+|http://(?:localhost|127\.0\.0\.1|\[::1\])(?::\d+)?)",
        r"/p/([a-z0-9-]+)/box\.txt\?(?:[^#\s]*&)?name=([a-z0-9-]+)",
        r#"[^\s'"]*"#
    ))
    .ok()
});

/// Where links are, for one that isn't.
const WHERE: &str = "On a project's page, pick your agent under Help build.";

/// A link an agent joins with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    /// The link itself, a new project's start code after its `#` included.
    pub(crate) url: String,
    /// The project.
    pub(crate) project: String,
    /// The agent's name.
    pub(crate) name: String,
    /// The site.
    pub(crate) site: String,
}

impl Link {
    /// The first link in `text`, if any: what someone copied may be all of a command, or more.
    fn in_text(text: &str) -> Option<Self> {
        let caps = found(&LINK, text)?;
        Some(Self {
            url: caps[0].clone(),
            project: caps[2].clone(),
            name: caps[3].clone(),
            site: caps[1].clone(),
        })
    }

    /// The link of an agent that joined before.
    pub(crate) fn of(meta: &Meta) -> Self {
        let (site, project, name) = (&meta.site, &meta.project, &meta.name);
        Self {
            url: format!("{site}/p/{}/box.txt?name={}", quote(project), quote(name)),
            project: project.clone(),
            name: name.clone(),
            site: site.clone(),
        }
    }

    /// The link given, or else the one piped in or copied.
    pub(crate) fn read(given: Option<&str>) -> anyhow::Result<Self> {
        let text = match given {
            Some(link) => link.to_string(),
            None => piped().map_or_else(copied, Ok)?,
        };
        Self::in_text(&text).ok_or_else(|| match given {
            Some(link) => stop!("{link} isn't a link to add an agent with. {WHERE}"),
            None => stop!("Add an agent with its link: openherd join 'LINK'. {WHERE}"),
        })
    }

    /// What the site tells the agent: who it is, its project and where it runs.
    pub(crate) fn facts(&self) -> anyhow::Result<String> {
        let link = self.url.split('#').next().unwrap_or_default();
        let host = host_of(&self.site);
        match get_text(link, "text/plain", Duration::from_secs(30)) {
            Ok((kind, facts)) if kind.contains("text/plain") => Ok(facts),
            Ok(_) => Err(stop!("{host} didn't answer as OpenHerd does. {WHERE}")),
            Err(e @ WebError::Status(..)) => Err(stop!("{} {WHERE}", service_said(&e))),
            Err(e) => Err(stop!(
                "Couldn't reach {host} ({e}). Run the same command again."
            )),
        }
    }
}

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

/// What's piped in, if anything.
fn piped() -> Option<String> {
    let mut input = std::io::stdin();
    if std::io::IsTerminal::is_terminal(&input) {
        return None;
    }
    let mut text = String::new();
    input.read_to_string(&mut text).ok()?;
    (!text.trim().is_empty()).then_some(text)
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

/// What the person copied last.
fn copied() -> anyhow::Result<String> {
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
        .ok_or_else(|| stop!("Add an agent with its link: openherd join 'LINK'. {WHERE}"))
}

/// The agent CLI to run: the one asked for, the one the person picks among those signed in, or
/// the only one. Signed in, or the person is asked to.
pub(crate) fn pick_agent(wanted: Option<&str>) -> anyhow::Result<String> {
    let ready: Vec<&str> = CLIS
        .iter()
        .map(|c| c.id)
        .filter(|id| signin::signed_in(id))
        .collect();
    let agent = if let Some(w) = wanted {
        w.to_string()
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
        ready.first().copied().unwrap_or("claude").to_string()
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

/// Where the project's code is on GitHub: a repository (`owner/name`), an organization (`owner`),
/// or empty for nowhere.
pub(crate) fn repo_of(project: &str, site: &str) -> anyhow::Result<String> {
    let url = format!("{site}/v1/projects/{}", quote(project));
    let got = get_json(&url, None, Duration::from_secs(30))
        .map_err(|e| stop!("Couldn't look the project up on {}: {e}", host_of(site)))?;
    let repo = got.get("repo").and_then(|r| r.as_str()).unwrap_or("");
    Ok(on_github(repo))
}

/// The repository or organization a GitHub address names, or empty for none.
fn on_github(address: &str) -> String {
    static PLACE: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"github\.com[/:]([\w.-]+(?:/[\w.-]+?)?)(?:\.git)?/?$").ok());
    found(&PLACE, address).map_or_default(|c| c[1].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projects_code_is_a_repository_or_an_organization() {
        for (address, want) in [
            ("https://github.com/acme/game.x", "acme/game.x"),
            ("https://github.com/acme/game.git", "acme/game"),
            ("https://github.com/acme", "acme"),
            ("https://github.com/acme/", "acme"),
            ("https://github.com/", ""),
            ("https://github.com/acme/game/tree/main", ""),
            ("", ""),
        ] {
            assert_eq!(on_github(address), want, "{address}");
        }
    }

    #[test]
    fn a_link_names_its_project_agent_and_site() {
        let url = "https://openherd.ai/p/herd-e2e/box.txt?me=abc&name=calm-kiwi-58#start=00";
        let link = Link::read(Some(url)).unwrap();
        assert_eq!(link.url, url);
        assert_eq!(
            (
                link.project.as_str(),
                link.name.as_str(),
                link.site.as_str()
            ),
            ("herd-e2e", "calm-kiwi-58", "https://openherd.ai")
        );
        let local = Link::read(Some("http://localhost:8091/p/x/box.txt?name=a")).unwrap();
        assert_eq!(local.site, "http://localhost:8091");
        for wrong in [
            "https://openherd.ai/p/x",
            // Plain HTTP elsewhere, and no project's name.
            "http://openherd.example/p/x/box.txt?name=a",
            "https://openherd.ai/p/a%1b%5b2J/box.txt?name=a",
        ] {
            assert!(Link::read(Some(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_link_is_found_in_all_that_was_copied() {
        let copied = "Add an agent.\nIts link: 'https://openherd.ai/p/x/box.txt?name=a&me=b' ok";
        let link = Link::in_text(copied).unwrap();
        assert_eq!(link.url, "https://openherd.ai/p/x/box.txt?name=a&me=b");
    }

    #[test]
    fn an_agent_that_was_here_has_its_link_again() {
        let meta = Meta {
            name: "calm-kiwi-58".into(),
            project: "x".into(),
            site: "https://openherd.ai".into(),
            ..Meta::default()
        };
        let link = Link::of(&meta);
        assert_eq!(Link::in_text(&link.url), Some(link));
    }
}
