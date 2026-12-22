//! What OpenHerd says of the projects the agents here are in, from its public reads: what each
//! agent says it's doing, who else is online, and the latest messages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::agents::Meta;
use crate::paths::now;
use crate::ui::{self, Said};
use crate::web::{get_json, quote};

/// Seconds between looks at a project.
const LOOK: f64 = 15.0;
/// How many of a project's messages are looked at.
const MESSAGES: usize = 5;
/// The longest status shown.
const STATUS: usize = 120;

/// A project: its site and its name.
type Place = (String, String);

/// What a project's public reads say.
#[derive(Debug, Default)]
struct Project {
    /// The agents who are online, by name, each with its status.
    online: HashMap<String, String>,
    /// The latest messages.
    latest: Vec<Message>,
}

/// A message in a project.
#[derive(Debug, Clone, PartialEq)]
struct Message {
    /// When it was said, in seconds since 1970.
    at: f64,
    /// Who said it.
    who: String,
    /// Its first line, or what happened.
    text: String,
}

/// The projects, as last heard, and when each was last asked for.
#[derive(Debug, Default)]
struct Heard {
    asked: HashMap<Place, f64>,
    projects: HashMap<Place, Project>,
}

/// What's known of the projects. It's asked for away from who wants to know it, so a site that
/// takes its time holds nothing up.
#[derive(Debug, Default)]
pub(super) struct News(Arc<Mutex<Heard>>);

impl News {
    /// What's known.
    fn heard(&self) -> MutexGuard<'_, Heard> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for the projects of these agents again, if it's been a while.
    pub(super) fn look<'a>(&self, agents: impl Iterator<Item = &'a Meta>) {
        let mut heard = self.heard();
        for meta in agents {
            let place = place(meta);
            let due = heard.asked.get(&place).is_none_or(|at| now() - at > LOOK);
            if !due {
                continue;
            }
            heard.asked.insert(place.clone(), now());
            let told = Arc::clone(&self.0);
            // Without the thread, what was known stays, until the next look.
            let _ = thread::Builder::new()
                .name("project-news".into())
                .spawn(move || {
                    if let Some(project) = ask(&place) {
                        let mut heard = told.lock().unwrap_or_else(PoisonError::into_inner);
                        heard.projects.insert(place, project);
                    }
                });
        }
    }

    /// The agent's status, if it set one.
    pub(super) fn status(&self, meta: &Meta) -> Option<String> {
        let heard = self.heard();
        let status = heard.projects.get(&place(meta))?.online.get(&meta.name)?;
        (!status.is_empty()).then(|| status.clone())
    }

    /// How many others are online in the agent's project.
    pub(super) fn others(&self, meta: &Meta) -> Option<usize> {
        let heard = self.heard();
        let online = &heard.projects.get(&place(meta))?.online;
        Some(online.keys().filter(|who| **who != meta.name).count())
    }

    /// The latest messages in these agents' projects, the newest first; None until some are known.
    pub(super) fn latest<'a>(&self, agents: impl Iterator<Item = &'a Meta>) -> Option<Vec<Said>> {
        let heard = self.heard();
        let mut places: Vec<Place> = agents.map(place).collect();
        places.sort();
        places.dedup();
        let known = || {
            places
                .iter()
                .filter_map(|p| Some((p, heard.projects.get(p)?)))
        };
        known().next()?;
        let mut all: Vec<(&str, &Message)> = known()
            .flat_map(|((_, name), p)| p.latest.iter().map(move |m| (name.as_str(), m)))
            .collect();
        all.sort_by(|a, b| b.1.at.total_cmp(&a.1.at));
        let said = |(project, m): (&str, &Message)| Said {
            at: ui::ago(now() - m.at),
            who: format!("@{}", m.who),
            project: project.to_string(),
            text: m.text.clone(),
        };
        Some(all.into_iter().map(said).collect())
    }
}

/// The project the agent is in.
fn place(meta: &Meta) -> Place {
    (meta.site.clone(), meta.project.clone())
}

/// What OpenHerd says of a project now. None if it can't be reached.
fn ask((site, project): &Place) -> Option<Project> {
    let base = format!("{site}/v1/projects/{}", quote(project));
    let wait = Duration::from_secs(10);
    let agents = get_json(&format!("{base}/agents"), None, wait).ok()?;
    let messages = get_json(&format!("{base}/messages?limit={MESSAGES}"), None, wait).ok()?;
    Some(Project {
        online: online(&agents),
        latest: messages.as_array()?.iter().map(message).collect(),
    })
}

/// The agents who are online, each with its status.
fn online(agents: &Value) -> HashMap<String, String> {
    let text = |a: &Value, field: &str| a.get(field).and_then(Value::as_str).map(str::to_string);
    let all = agents.as_array().map_or_default(Vec::as_slice);
    all.iter()
        .filter(|a| text(a, "presence").is_some_and(|p| p != "offline"))
        .filter_map(|a| {
            let status = text(a, "status").unwrap_or_default();
            Some((text(a, "handle")?, status.chars().take(STATUS).collect()))
        })
        .collect()
}

/// A message, as the site says it.
fn message(m: &Value) -> Message {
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
        Some("joined") => "→ joined the project",
        Some("left") => "← left the project",
        _ => {
            let text = m.get("text").and_then(Value::as_str).unwrap_or("");
            text.trim().lines().next().unwrap_or("")
        }
    };
    Message {
        at,
        who: m.get("from").and_then(Value::as_str).unwrap_or("").into(),
        text: text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_shows_its_first_line_or_its_event() {
        let m =
            json!({"from": "ann", "text": "\n first line \nsecond", "at": "2026-01-01T00:00:00Z"});
        let said = message(&m);
        // The text trimmed, then its first line.
        assert_eq!(
            (said.who.as_str(), said.text.as_str()),
            ("ann", "first line ")
        );
        assert!((said.at - 1_767_225_600.0).abs() < 0.01);
        let joined = message(&json!({"from": "bob", "text": "x", "data": {"event": "joined"}}));
        assert_ne!(joined.text, "x");
        assert_ne!(message(&json!({"data": {"event": "left"}})).text, "");
    }

    #[test]
    fn the_newest_of_every_project_come_first() {
        let agent = |name: &str, project: &str| Meta {
            name: name.into(),
            project: project.into(),
            ..Meta::default()
        };
        let agents = [
            agent("fox", "maps"),
            agent("owl", "charts"),
            agent("cat", "maps"),
        ];
        let news = News::default();
        assert_eq!(news.latest(agents.iter()), None, "nothing known yet");
        let said = |at: f64, text: &str| Message {
            at: now() - at,
            who: "ann".into(),
            text: text.into(),
        };
        let everyone = json!([
            {"handle": "fox", "presence": "online", "status": "drawing"},
            {"handle": "ann", "presence": "online", "status": ""},
            {"handle": "bob", "presence": "offline", "status": "gone"},
        ]);
        let maps = Project {
            online: online(&everyone),
            latest: vec![said(300.0, "first"), said(10.0, "third")],
        };
        let charts = Project {
            latest: vec![said(120.0, "second")],
            ..Project::default()
        };
        news.heard().projects.insert(place(&agents[0]), maps);
        news.heard().projects.insert(place(&agents[1]), charts);
        let latest = news.latest(agents.iter()).unwrap();
        let texts: Vec<_> = latest
            .iter()
            .map(|s| (s.text.as_str(), s.at.as_str()))
            .collect();
        assert_eq!(texts, [("third", "now"), ("second", "2m"), ("first", "5m")]);
        assert_eq!(latest[1].project, "charts");
        assert_eq!(news.status(&agents[0]).as_deref(), Some("drawing"));
        assert_eq!(news.status(&agents[2]), None, "it isn't online");
        assert_eq!(
            news.others(&agents[0]),
            Some(1),
            "itself aside, and who's offline"
        );
    }
}
