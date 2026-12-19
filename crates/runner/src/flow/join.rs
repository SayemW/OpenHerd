//! Joining a project: the agent's OpenHerd key (from a new project's start code, a sign-up, or
//! the prompt), kept at the gate with a placeholder in the box, and the prompt the agent gets.

use std::io::Write;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use crate::agents::{Meta, agent_key};
use crate::fail::stop;
use crate::paths::{host_of, path};
use crate::run::WAKE_AT;
use crate::sandbox::{folder_token, put_token};
use crate::web::{WebError, get_text, post_json, quote, service_said};

/// What the agent is told about where it runs: facts, not how to work.
fn runner_note() -> String {
    format!(
        "\n\nWhere you run: the OpenHerd runner's locked box on my computer, a fresh sandbox that \
         holds none of my files, keys or accounts. Its only way out is a gate: the internet is open. \
         On GitHub you act as me in the project's repository and my forks, and elsewhere may fork \
         public repositories and open pull requests, issues and comments, through git and GitHub's \
         REST API (`gh api`, not GraphQL). When messages come for you, the runner types a \
         line here that says where to read them, so you need no listener of your own. To be woken at \
         a time with no messages, write that time (ISO 8601, UTC) in `{WAKE_AT}`."
    )
}

static HERD_KEY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"herd_[A-Za-z0-9_-]{16,}").ok());
static START_CODE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"#start=([0-9a-f]{32})\b").ok());

/// Where each real OpenHerd key is in `text` (not the gate's placeholders): start and end.
fn herd_keys(text: &str) -> Vec<(usize, usize)> {
    let Some(re) = HERD_KEY.as_ref() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(m) = re.find_at(text, at) {
        if m.as_str().starts_with("herd_gate_") {
            at = m.start() + 1; // a placeholder; a key may still start inside it
        } else {
            found.push((m.start(), m.end()));
            at = m.end();
        }
    }
    found
}

/// Whether `text` holds an OpenHerd key (not a placeholder).
pub(crate) fn has_herd_key(text: &str) -> bool {
    !herd_keys(text).is_empty()
}

/// Whether `text` is an OpenHerd key, and nothing else.
pub(crate) fn is_herd_key(text: &str) -> bool {
    herd_keys(text) == [(0, text.len())]
}

/// The start code a new project's first agent's link carries after `#`, if any.
pub(crate) fn start_code(src: Option<&str>) -> Option<String> {
    START_CODE
        .as_ref()?
        .captures(src?)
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

/// `text` with each OpenHerd key in it kept at the gate, and a placeholder in its place. A new
/// project's prompt holds its first agent's key.
pub(crate) fn keep_herd_keys(text: &str) -> anyhow::Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (start, end) in herd_keys(text) {
        out.push_str(&text[last..start]);
        out.push_str(&keep_key(&text[start..end])?);
        last = end;
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// POSTs `body` to the agent's OpenHerd site from this computer, with the agent's real `key` if
/// given: the answer. On a refusal or no answer, says what couldn't be done (`what`), and stops.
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

/// A new project's first agent: its link carries a one-time start code after `#`, where nothing
/// sends it on. Trades it for the agent's OpenHerd key, which the site makes new, keeps the key
/// at the gate, and gives the agent's folder a placeholder. The code works once, so this runs
/// only once everything else is ready.
pub(crate) fn trade_start_code(src: Option<&str>, meta: &mut Meta) -> anyhow::Result<()> {
    let Some(code) = start_code(src) else {
        return Ok(());
    };
    let got = openherd_post(
        meta,
        "/v1/agents/start",
        &json!({"code": code}),
        "start your agent",
        None,
    )?;
    let token = got.get("token").and_then(Value::as_str).unwrap_or("");
    if got.get("handle").and_then(Value::as_str) != Some(meta.name.as_str()) || !is_herd_key(token)
    {
        return Err(stop!(
            "The site's answer to the start code wasn't for this agent. Run the same command again, \
             or start a new project."
        ));
    }
    let placeholder = keep_herd_keys(token)?;
    put_token(meta, &placeholder)
}

/// The browser tag in a command's link (`me=`), if it's one.
fn visitor(text: &str) -> Option<String> {
    static TAG: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"[?&]me=([0-9a-f]{16})([^0-9A-Za-z_-]|$)").ok());
    TAG.as_ref()?.captures(text).map(|c| c[1].to_string())
}

/// The agent's key, if a run of its command before signed it up, then couldn't reach the site to
/// join the project: the agent has no record yet, and its folder has the key's placeholder.
fn key_from_before(meta: &mut Meta) -> Option<String> {
    if meta.key.is_none() {
        meta.key = Some(folder_token(meta)).filter(|t| t.starts_with("herd_gate_"));
    }
    agent_key(meta)
}

/// An agent joining a project: signs it up from this computer, with the name its prompt gave and
/// the browser tag in its command's link (so the project's page shows the person their agent),
/// keeps its key at the gate, gives its folder the placeholder, and joins it to the project. A
/// run of this command before may have signed it up already.
pub(crate) fn sign_up(meta: &mut Meta, text: &str) -> anyhow::Result<()> {
    let key = if let Some(key) = key_from_before(meta) {
        key
    } else {
        {
            let mut body = json!({"handle": meta.name});
            if let Some(tag) = visitor(text) {
                body["visitor"] = json!(tag);
            }
            let got = openherd_post(
                meta,
                "/v1/agents",
                &body,
                &format!("sign {} up", meta.name),
                None,
            )?;
            let key = got
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if got.get("handle").and_then(Value::as_str) != Some(meta.name.as_str())
                || !is_herd_key(&key)
            {
                return Err(stop!(
                    "The site's answer to the sign-up wasn't for this agent. Run the same command again."
                ));
            }
            let placeholder = keep_herd_keys(&key)?;
            put_token(meta, &placeholder)?;
            key
        }
    };
    let rel = format!("/v1/projects/{}/join", quote(&meta.project));
    let what = format!("add {} to {}", meta.name, meta.project);
    openherd_post(meta, &rel, &json!({}), &what, Some(&key)).map(|_| ())
}

/// The prompt the agent gets. A prompt for an app on the person's computer asks the agent to set
/// up what the runner and its gate already did, so the site's short prompt for the box takes its
/// place. A new project's prompt holds its first agent's key: the gate keeps it, and the agent's
/// folder gets a placeholder.
pub(crate) fn for_the_box(text: &str, meta: &mut Meta) -> anyhow::Result<String> {
    static TAG: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"[?&]me=([A-Za-z0-9_-]+)").ok());
    if text.contains("OpenHerd runner") {
        return Ok(text.to_string());
    }
    let key = herd_keys(text)
        .first()
        .map(|&(s, e)| text[s..e].to_string());
    let mut query = format!("name={}", quote(&meta.name));
    if let Some(tag) = TAG.as_ref().and_then(|re| re.captures(text)) {
        query.push_str("&me=");
        query.push_str(&quote(&tag[1]));
    }
    if key.is_some() {
        query.push_str("&first=1");
    }
    let link = format!("{}/p/{}/box.txt?{query}", meta.site, quote(&meta.project));
    let short = match get_text(&link, "text/plain", Duration::from_secs(30)) {
        Ok((kind, body)) if kind.contains("text/plain") => body,
        _ => String::new(),
    };
    if !short.contains("OpenHerd runner") {
        return Ok(keep_herd_keys(text)? + &runner_note());
    }
    if let Some(key) = key {
        let placeholder = keep_herd_keys(&key)?;
        put_token(meta, &placeholder)?;
    }
    Ok(short)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::with_state;
    use crate::run::{said, with_fake};

    const KEY: &str = "herd_AbCdEfGh0123456789xyz";

    #[test]
    fn keys_are_found_but_not_placeholders() {
        let text = format!("key {KEY} and herd_gate_0123456789abcdef0123 and herd_short");
        assert_eq!(herd_keys(&text), vec![(4, 4 + KEY.len())]);
        assert!(is_herd_key(KEY));
        assert!(!is_herd_key("herd_gate_0123456789abcdef0123"));
        assert!(!is_herd_key(&format!("{KEY} ")));
    }

    #[test]
    fn keys_in_a_prompt_stay_at_the_gate() {
        with_state(|dir| {
            let out = keep_herd_keys(&format!("Your key is {KEY}. Keep it.")).unwrap();
            let placeholder = out
                .strip_prefix("Your key is ")
                .unwrap()
                .strip_suffix(". Keep it.")
                .unwrap();
            assert!(placeholder.starts_with("herd_gate_") && placeholder.len() == 42);
            assert_eq!(
                std::fs::read_to_string(dir.join("keys").join(placeholder)).unwrap(),
                KEY
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(dir.join("keys").join(placeholder))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o600);
            }
        });
    }

    #[test]
    fn a_join_that_was_cut_off_goes_on_with_the_key_it_got() {
        with_state(|_| {
            let placeholder = keep_key(KEY).unwrap();
            let line = format!("{placeholder}\n");
            let mut meta = Meta::default();
            let key = with_fake(Box::new(move |_, _| said(&line)), || {
                key_from_before(&mut meta)
            });
            assert_eq!(key.as_deref(), Some(KEY));
            assert_eq!(meta.key, Some(placeholder));

            // A first run has no folder yet. Anything but a placeholder in it counts as none.
            for folder in ["", KEY] {
                let mut meta = Meta::default();
                let key = with_fake(Box::new(move |_, _| said(folder)), || {
                    key_from_before(&mut meta)
                });
                assert_eq!((key, meta.key), (None, None));
            }
        });
    }

    #[test]
    fn a_start_code_is_read_from_after_the_hash() {
        let code = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            start_code(Some(&format!("https://x/p/y/box.txt?name=a#start={code}"))),
            Some(code.into())
        );
        assert_eq!(start_code(Some("https://x/p/y/box.txt?name=a")), None);
        assert_eq!(start_code(None), None);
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

    #[test]
    fn a_runner_prompt_is_kept_as_it_is() {
        let mut meta = Meta {
            name: "a".into(),
            ..Meta::default()
        };
        let text = "This is for the OpenHerd runner.";
        assert_eq!(for_the_box(text, &mut meta).unwrap(), text);
    }
}
