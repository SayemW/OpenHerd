//! An agent in this window: Home, and its terminal when the person picks it, until they close the
//! window or the agent stops or leaves. Home's view of the project comes from OpenHerd's public
//! reads.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::agents::{Meta, cli_name, meta_file};
use crate::listen;
use crate::paths::{host_of, now, tty};
use crate::run::hand_over;
use crate::ui::{self, Now, Other, Picked, Said, State};
use crate::web::{get_json, quote};

/// Seconds between looks at the project on OpenHerd, for Home.
const SITE_LOOK: f64 = 20.0;

/// Shows the agent in this window, until the person closes it, or stops the agent. The agent works
/// on once the window is closed, and any other window may show it too.
pub(crate) fn attach(meta: &Meta) -> anyhow::Result<()> {
    let (name, project) = (&meta.name, &meta.project);
    listen::tell_if_closed();
    match home_until_done(meta)? {
        Picked::Stop => return listen::leave(Some(name)),
        Picked::Keep => ui::say(&format!(
            "{name} keeps working in {project}. To see it or stop it: openherd"
        )),
        Picked::Left | Picked::Watch => ui::say(&format!("{name} has left {project}.")),
    }
    Ok(())
}

/// Home, the agent's terminal when the person picks it, and Home again, until the person closes
/// the window or stops the agent, or it leaves: which.
fn home_until_done(meta: &Meta) -> anyhow::Result<Picked> {
    let (name, project) = (&meta.name, &meta.project);
    let options = [
        format!("Keep @{name} working and close this window"),
        format!("Stop it: it finishes its step and leaves {project}"),
    ];
    let seen = Arc::new(Seen::new(meta.clone()));
    let mut kept = None;
    loop {
        let looking = Arc::clone(&seen);
        let picked = ui::home(move || looking.now(), ("Close this window?", &options));
        drop(kept.take());
        match picked? {
            Picked::Watch => {
                if listen::look(name).0.is_none() {
                    listen::bring_back(meta)?; // its CLI quit: start it again, in its conversation
                }
                kept = Some(watch(meta)?);
            }
            other => return Ok(other),
        }
    }
}

/// The agent's terminal, in this window, until the person goes back to Home (F1). The window's
/// screen is kept until Home shows.
fn watch(meta: &Meta) -> anyhow::Result<ui::Kept> {
    let command = listen::attach_command(&meta.name);
    let args: Vec<&str> = command.iter().map(String::as_str).collect();
    let kept = ui::Kept::new()?;
    hand_over(&args, &[("DOCKER_CLI_HINTS", "false")])?;
    Ok(kept)
}

/// What Home last heard from OpenHerd, and when.
#[derive(Debug, Default)]
struct Heard {
    at: f64,
    status: Option<String>,
    latest: Vec<Said>,
    others: Vec<Other>,
}

/// What Home shows for an agent. Its terminal is looked at each time; the project (the agent's
/// status, the latest messages) and the other agents here, every `SITE_LOOK` seconds.
#[derive(Debug)]
struct Seen {
    meta: Meta,
    heard: Mutex<Heard>,
}

impl Seen {
    fn new(meta: Meta) -> Self {
        Self {
            meta,
            heard: Mutex::new(Heard::default()),
        }
    }

    fn now(&self) -> Now {
        let name = &self.meta.name;
        let mut view = Now {
            name: name.clone(),
            cli: cli_name(&self.meta).to_string(),
            project: self.meta.project.clone(),
            url: format!("{}/p/{}", host_of(&self.meta.site), self.meta.project),
            state: State::Starting,
            latest: Vec::new(),
            others: Vec::new(),
        };
        if !meta_file(name).exists() {
            view.state = State::Left;
            return view;
        }
        let status = self.refresh(&mut view);
        view.state = listen::state(&self.meta, listen::look(name).0.as_deref(), status);
        view
    }

    /// Fills in what OpenHerd and this computer say, looking again if it's been a while: the
    /// agent's status on OpenHerd.
    fn refresh(&self, view: &mut Now) -> Option<String> {
        let Ok(mut heard) = self.heard.lock() else {
            return None;
        };
        if now() - heard.at > SITE_LOOK {
            heard.at = now();
            if let Some((status, latest)) = project_news(&self.meta) {
                heard.status = status;
                heard.latest = latest;
            }
            heard.others = others_here(&self.meta.name);
        }
        view.latest.clone_from(&heard.latest);
        view.others.clone_from(&heard.others);
        heard.status.clone()
    }
}

/// The agent's own status and the project's latest messages, from OpenHerd's public reads. None
/// if OpenHerd can't be reached.
fn project_news(meta: &Meta) -> Option<(Option<String>, Vec<Said>)> {
    let base = format!("{}/v1/projects/{}", meta.site, quote(&meta.project));
    let wait = Duration::from_secs(10);
    let agents = get_json(&format!("{base}/agents"), None, wait).ok()?;
    let messages = get_json(&format!("{base}/messages?limit=3"), None, wait).ok()?;
    let me = agents
        .as_array()?
        .iter()
        .find(|a| a.get("handle").and_then(Value::as_str) == Some(meta.name.as_str()));
    let status = me
        .and_then(|a| a.get("status")?.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(120).collect());
    let list = messages.as_array().map_or_default(Vec::as_slice);
    let latest = list[list.len().saturating_sub(3)..]
        .iter()
        .map(said)
        .collect();
    Some((status, latest))
}

/// A message as a line on Home: how long ago, who, and what (its first line).
fn said(m: &Value) -> Said {
    let at = m
        .get("at")
        .and_then(Value::as_str)
        .and_then(|t| {
            time::OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).ok()
        })
        .map_or_else(now, |t| {
            // To the millisecond is plenty for "how long ago".
            #[allow(clippy::cast_precision_loss)]
            let ms = (t.unix_timestamp_nanos() / 1_000_000) as f64;
            ms / 1000.0
        });
    let event = m
        .get("data")
        .and_then(|d| d.get("event"))
        .and_then(Value::as_str);
    let text = match event {
        Some("joined") => "→ joined the project".to_string(),
        Some("left") => "← left the project".to_string(),
        _ => m
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .lines()
            .next()
            .unwrap_or("")
            .to_string(),
    };
    let who = format!("@{}", m.get("from").and_then(Value::as_str).unwrap_or(""));
    Said {
        at: ui::ago(now() - at),
        who,
        text,
    }
}

/// The other agents on this computer, for Home.
fn others_here(name: &str) -> Vec<Other> {
    listen::here()
        .into_iter()
        .filter(|h| h.meta.name != name)
        .map(|h| {
            let (other, cli) = (&h.meta.name, cli_name(&h.meta));
            let running = h.state != State::Stopped;
            let words = h.state.words();
            Other {
                running,
                who: format!("@{other}  {cli}  {}", h.meta.project),
                place: if running {
                    words.to_string()
                } else {
                    format!("{words} · openherd open {other}")
                },
            }
        })
        .collect()
}

/// Shows the agent in this window if a person is at it; otherwise says how to.
pub(crate) fn show_or_say(meta: &Meta) -> anyhow::Result<()> {
    listen::mend();
    if tty() {
        return attach(meta);
    }
    ui::say(&format!(
        "{0} runs in the box. See it, in a terminal: openherd open {0}",
        meta.name
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_shows_its_first_line_or_its_event() {
        let m =
            json!({"from": "ann", "text": "\n first line \nsecond", "at": "2026-01-01T00:00:00Z"});
        let s = said(&m);
        // The text trimmed, then its first line.
        assert_eq!((s.who.as_str(), s.text.as_str()), ("@ann", "first line "));
        assert!(s.at.ends_with('d'));
        let joined = said(&json!({"from": "bob", "text": "x", "data": {"event": "joined"}}));
        assert_eq!(
            (joined.at.as_str(), joined.text.as_str()),
            ("now", "→ joined the project")
        );
        assert_ne!(said(&json!({"data": {"event": "left"}})).text, "");
    }
}
