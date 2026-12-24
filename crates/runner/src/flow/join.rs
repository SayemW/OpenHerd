//! Joining a project: the agent's OpenHerd key (from a new project's start code, or a sign-up),
//! kept at the gate with a placeholder in the box.

use std::io::Write;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use super::link::known_site;
use crate::agents::{Meta, agent_key, joining_meta, save_joining};
use crate::fail::stop;
use crate::paths::{host_of, path};
use crate::sandbox::put_token;
use crate::signin::github_key;
use crate::web::{WebError, post_json, quote, service_said};

static HERD_KEY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^herd_[A-Za-z0-9_-]{16,}$").ok());
static START_CODE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"#start=([0-9a-f]{32})\b").ok());

/// Whether `text` is an OpenHerd key, and nothing else: not the gate's placeholder for one.
fn is_herd_key(text: &str) -> bool {
    HERD_KEY.as_ref().is_some_and(|re| re.is_match(text)) && !text.starts_with("herd_gate_")
}

/// The start code a new project's first agent's link carries after `#`, if any.
fn start_code(link: &str) -> Option<String> {
    START_CODE
        .as_ref()?
        .captures(link)
        .map(|c| c[1].to_string())
}

/// Keeps `key` with the gate, under a new placeholder that works only through the gate: the
/// placeholder.
fn keep_key(key: &str) -> anyhow::Result<String> {
    let placeholder = format!("herd_gate_{}", uuid::Uuid::new_v4().simple());
    let file = path(&["keys", &placeholder]);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(key.as_bytes())?;
    Ok(placeholder)
}

/// POSTs `body` to the agent's OpenHerd site from this computer, with the agent's real `key`, or
/// what says whose agent it is ([`whose`]), if given: the answer. On a refusal or no answer, says what couldn't be done (`what`), and stops.
pub(crate) fn openherd_post(
    meta: &Meta,
    rel: &str,
    body: &Value,
    what: &str,
    key: Option<&str>,
) -> anyhow::Result<Value> {
    post_json(
        &format!("{}{rel}", meta.site),
        body,
        key,
        Duration::from_secs(30),
    )
    .map_err(|e| match e {
        WebError::Status(..) => stop!("Couldn't {what}: {}", service_said(&e)),
        WebError::Net(why) => stop!(
            "Couldn't reach {} to {what} ({why}). Run the same command again.",
            host_of(&meta.site)
        ),
    })
}

/// Joins the agent to its project, with its OpenHerd key at the gate: a new project's first agent
/// with the start code in its `link`, any other with a sign-up.
pub(crate) fn join(link: &str, meta: &mut Meta) -> anyhow::Result<()> {
    match start_code(link) {
        Some(code) => trade_start_code(&code, meta),
        None => sign_up(meta, link),
    }
}

/// A new project's first agent: its link carries a one-time start code after `#`, where nothing
/// sends it on. Trades it for the agent's OpenHerd key, which the site makes new, keeps the key
/// at the gate, and gives the agent's folder a placeholder. The code works once, so this runs
/// only once everything else is ready.
fn trade_start_code(code: &str, meta: &mut Meta) -> anyhow::Result<()> {
    let body = json!({"code": code});
    let whose = whose(meta);
    let what = "start your agent";
    let got = openherd_post(meta, "/v1/agents/start", &body, what, whose.as_deref())?;
    let token = got.get("token").and_then(Value::as_str).unwrap_or("");
    if got.get("handle").and_then(Value::as_str) != Some(meta.name.as_str()) || !is_herd_key(token)
    {
        return Err(stop!(
            "The site's answer to the start code wasn't for this agent. Run the same command again, \
             or start a new project."
        ));
    }
    let placeholder = keep_key(token)?;
    put_token(meta, &placeholder)
}

/// The key of the person's GitHub sign-in, for the site to ask GitHub whose new agent this is. It can
/// write to their public repositories, so only OpenHerd's own site gets it, or one the person runs
/// themselves (`known_site`): never one that a link names.
fn whose(meta: &Meta) -> Option<String> {
    known_site(&meta.site).then(github_key).flatten()
}

/// The browser tag in a link (`me=`), if it's one.
fn visitor(link: &str) -> Option<String> {
    static TAG: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"[?&]me=([0-9a-f]{16})([^0-9A-Za-z_-]|$)").ok());
    TAG.as_ref()?.captures(link).map(|c| c[1].to_string())
}

/// An agent joining a project: signs it up from this computer, unless a run of this command before
/// did and then couldn't reach the site to join, and joins it to the project.
fn sign_up(meta: &mut Meta, link: &str) -> anyhow::Result<()> {
    let key = match key_from_before(meta) {
        Some(key) => key,
        None => new_key(meta, link)?,
    };
    let rel = format!("/v1/projects/{}/join", quote(&meta.project));
    let what = format!("add {} to {}", meta.name, meta.project);
    openherd_post(meta, &rel, &json!({}), &what, Some(&key)).map(|_| ())
}

/// The agent's key, if a run of its command before got it one from this site.
fn key_from_before(meta: &mut Meta) -> Option<String> {
    let before = joining_meta(&meta.name).filter(|b| b.site == meta.site)?;
    meta.key = before.key;
    agent_key(meta)
}

/// Signs the agent up, with the name and the browser tag in its link (so
/// the project's page shows the person their agent): its key, which the gate keeps, and its folder
/// gets the placeholder of.
fn new_key(meta: &mut Meta, link: &str) -> anyhow::Result<String> {
    let mut body = json!({"handle": meta.name});
    if let Some(tag) = visitor(link) {
        body["visitor"] = json!(tag);
    }
    let what = format!("sign {} up", meta.name);
    let whose = whose(meta);
    let got = openherd_post(meta, "/v1/agents", &body, &what, whose.as_deref())?;
    let key = got.get("token").and_then(Value::as_str).unwrap_or("");
    if got.get("handle").and_then(Value::as_str) != Some(meta.name.as_str()) || !is_herd_key(key) {
        return Err(stop!(
            "The site's answer to the sign-up wasn't for this agent. Run the same command again."
        ));
    }
    let placeholder = keep_key(key)?;
    put_token(meta, &placeholder)?;
    save_joining(meta)?;
    Ok(key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::with_state;

    const KEY: &str = "herd_AbCdEfGh0123456789xyz";

    #[test]
    fn a_key_is_told_from_its_placeholder() {
        assert!(is_herd_key(KEY));
        for other in ["herd_gate_0123456789abcdef0123", "herd_short", ""] {
            assert!(!is_herd_key(other), "{other}");
        }
        assert!(!is_herd_key(&format!("{KEY} ")));
    }

    #[test]
    fn a_key_stays_at_the_gate() {
        with_state(|dir| {
            let placeholder = keep_key(KEY).unwrap();
            assert!(placeholder.starts_with("herd_gate_") && placeholder.len() == 42);
            let kept = dir.join("keys").join(placeholder);
            assert_eq!(std::fs::read_to_string(&kept).unwrap(), KEY);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(kept).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
        });
    }

    #[test]
    fn a_join_that_was_cut_off_goes_on_with_the_key_it_got() {
        with_state(|_| {
            let agent = |site: &str| Meta {
                name: "calm-kiwi-58".into(),
                site: site.into(),
                ..Meta::default()
            };
            let mut first = agent("https://openherd.ai");
            assert_eq!(key_from_before(&mut first), None, "a first run");
            first.key = Some(keep_key(KEY).unwrap());
            save_joining(&first).unwrap();

            let mut again = agent("https://openherd.ai");
            assert_eq!(key_from_before(&mut again).as_deref(), Some(KEY));
            assert_eq!(again.key, first.key);
            let mut elsewhere = agent("https://another.example");
            assert_eq!(key_from_before(&mut elsewhere), None, "another site's key");
            assert!(
                crate::agents::agents().is_empty(),
                "it isn't an agent here yet"
            );
        });
    }

    #[test]
    fn only_openherds_own_site_hears_whose_agent_it_is() {
        with_state(|_| {
            let to = |site: &str| {
                whose(&Meta {
                    site: site.into(),
                    ..Meta::default()
                })
            };
            assert_eq!(to("https://openherd.ai"), None, "not signed in");
            let login = path(&["secrets", crate::signin::GITHUB_LOGIN]);
            crate::paths::write_private(&login, r#"{"key": "gho_mine", "login": "me"}"#).unwrap();
            assert_eq!(to("https://openherd.ai").as_deref(), Some("gho_mine"));
            for other in ["https://openherd.example", "https://openherd.ai.example"] {
                assert_eq!(to(other), None, "a link can name any site");
            }
        });
    }

    #[test]
    fn a_start_code_is_read_from_after_the_hash() {
        let code = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            start_code(&format!("https://x/p/y/box.txt?name=a#start={code}")),
            Some(code.into())
        );
        assert_eq!(start_code("https://x/p/y/box.txt?name=a"), None);
    }

    #[test]
    fn a_visitor_tag_is_sixteen_hex() {
        assert_eq!(
            visitor("…?me=0123456789abcdef&name=x"),
            Some("0123456789abcdef".into())
        );
        assert_eq!(
            visitor("…?me=0123456789abcdef"),
            Some("0123456789abcdef".into())
        );
        assert_eq!(visitor("…?me=0123456789abcdefZ"), None);
        assert_eq!(visitor("…?me=short"), None);
    }
}
