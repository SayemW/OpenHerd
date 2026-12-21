//! The agent's window: Home, and its terminal when the person picks it, until the agent stops,
//! leaves or moves to another window. Home's view of the project comes from OpenHerd's public
//! reads.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::agents::{Meta, agents, cli_name, meta_file};
use crate::listen;
use crate::paths::{host_of, now, tty};
use crate::run::{BOX, hand_over};
use crate::ui::{self, Now, Other, Picked, Said, State};
use crate::web::{get_json, quote};

/// Seconds between looks at the project on OpenHerd, for Home.
const SITE_LOOK: f64 = 20.0;

/// Shows the agent in this window, which from now on is its window: the agent works while it's
/// open, and leaves once it closes. One window at a time: this one takes it over from another,
/// if the person says so (`take`: they did).
pub(crate) fn attach(meta: &Meta, take: bool) -> anyhow::Result<()> {
    let name = &meta.name;
    if listen::window_open(name) && !take {
        let options = [
            "Move it to this window".to_string(),
            "Leave it there".to_string(),
        ];
        let question = format!("@{name} is already open in another window.");
        let mut asked = ui::Ask::new(&question, &options);
        asked.hint = format!("↑↓ choose · Enter · either way there's only ever one @{name}");
        if ui::ask(&asked) != Some(0) {
            ui::say(&format!("{name} stays in its other window."));
            return Ok(());
        }
    }
    let window = listen::claim_window(name)?;
    let picked = home_until_done(meta, window.since);
    // This window stops saying it shows the agent before the agent leaves: else its next beat
    // would write the window file `forget` removes.
    drop(window);
    match picked? {
        Picked::Stop => listen::leave(Some(name)),
        Picked::Moved => {
            ui::say(&format!("{name} moved to another window."));
            Ok(())
        }
        Picked::Left | Picked::Watch => {
            ui::say(&format!("{name} has left {}.", meta.project));
            Ok(())
        }
    }
}

/// Home, the agent's terminal when the person picks it, and Home again, until the person stops
/// the agent, or it leaves or moves to another window: which.
fn home_until_done(meta: &Meta, since: f64) -> anyhow::Result<Picked> {
    let (name, project) = (&meta.name, &meta.project);
    let question = format!(
        "Stop @{name}?\nIt finishes its current step, may post a last message\nand leaves {project}."
    );
    let options = ["Stop and leave".to_string(), "Keep working".to_string()];
    let seen = Arc::new(Seen::new(meta.clone(), since));
    let mut kept = None;
    loop {
        let looking = Arc::clone(&seen);
        let picked = ui::home(move || looking.now(), (&question, &options));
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
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into());
    let term = format!("TERM={term}");
    let args = [
        "docker", "exec", "-it", "-u", "agent", "-e", &term, BOX, "tmux", "-u", "attach", "-d",
        "-t", &meta.name,
    ];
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
    /// When this window opened: a window file that names another time is a later window's.
    since: f64,
    heard: Mutex<Heard>,
}

impl Seen {
    fn new(meta: Meta, since: f64) -> Self {
        Self {
            meta,
            since,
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
        if listen::moved(name, self.since) {
            view.state = State::Moved;
            return view;
        }
        let status = self.refresh(&mut view);
        view.state = state(&self.meta, listen::look(name).0.as_deref(), status);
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

/// What the agent is doing, from its terminal's screen (None when it isn't running) and its
/// `status` on OpenHerd. An app whose usage has run out may still show itself at work (`OpenCode`
/// retries), so that comes first, as in `openherd status`.
fn state(meta: &Meta, screen: Option<&str>, status: Option<String>) -> State {
    let Some(screen) = screen else {
        return State::Stopped;
    };
    if let Some(ran_out) = listen::spent(meta, screen) {
        return State::OutOfUsage(ran_out.back_said());
    }
    match listen::asking(screen) {
        Some(q) => State::Asking(q),
        None if listen::working(meta, screen) => State::Working(status),
        None => State::Waiting(status),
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
    agents()
        .into_iter()
        .filter(|m| m.name != name)
        .map(|m| {
            let other = &m.name;
            let who = format!("@{other}  {}  {}", cli_name(&m), m.project);
            let (running, place) = if listen::window_open(other) {
                (true, "in another window".to_string())
            } else if listen::window_file(other).exists() && listen::listener_pid(other).is_none() {
                (false, format!("stopped · openherd open {other}"))
            } else {
                (true, "running with no window".to_string())
            };
            Other {
                running,
                who,
                place,
            }
        })
        .collect()
}

/// Where an agent here is, for the welcome list: where, and what picking it does.
pub(crate) fn state_here(name: &str) -> (&'static str, &'static str) {
    if listen::window_open(name) {
        return ("in another window", "Move here");
    }
    let listening = listen::listener_pid(name).is_some();
    if listen::window_file(name).exists() && !listening {
        return ("stopped when its window closed", "Continue");
    }
    (
        if listening {
            "running with no window"
        } else {
            "stopped"
        },
        "Open",
    )
}

/// Opens the agent in this window if a person is at it; otherwise says how to.
pub(crate) fn show_or_say(meta: &Meta, take: bool) -> anyhow::Result<()> {
    if tty() {
        listen::tell_strays(Some(&meta.name));
        return attach(meta, take);
    }
    ui::say(&format!(
        "{0} runs in the box. Open it in a terminal, which then is its window: openherd open {0}",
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

    #[test]
    fn an_app_out_of_usage_shows_as_such_with_when_it_comes_back() {
        let agent = |app: &str| Meta {
            name: "quick-otter-12".into(),
            agent: app.into(),
            ..Meta::default()
        };
        let quota = "> Reply with the single word hi.\n\n⚠ You've reached your Antigravity \
                     Starter Quota quota limit. Resets Dec 22 at 8:04 AM.\n────────\n>\n";
        assert_eq!(
            state(&agent("antigravity"), Some(quota), Some("idle".into())),
            State::OutOfUsage(Some("\"Resets Dec 22 at 8:04 AM\"".into()))
        );
        // OpenCode retrying shows itself at work: its usage has run out all the same.
        let retrying = "Free usage exceeded, subscribe to Go [retrying in 1h 12m attempt #1] esc \
                        interrupt\n";
        let opencode = state(&agent("opencode"), Some(retrying), None);
        assert_eq!(
            opencode,
            State::OutOfUsage(Some("\"retrying in 1h 12m\"".into()))
        );
        assert_eq!(
            state(&agent("opencode"), Some("Free usage exceeded\n"), None),
            State::OutOfUsage(None)
        );
        let idle = "╭────╮\n│ > \n╰────╯\n  ? for shortcuts\n";
        assert_eq!(
            state(&agent("claude"), Some(idle), None),
            State::Waiting(None)
        );
        assert_eq!(state(&agent("claude"), None, None), State::Stopped);
    }
}
