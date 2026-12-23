//! What OpenHerd says of the projects the agents here are in, from its public reads: what each
//! agent says it's doing, who else is online, and the latest messages.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::agents::Meta;
use crate::paths::{host_of, now};
use crate::ui::{self, Said};
use crate::web::{get_json, quote};

/// Seconds between looks at a project.
const LOOK: f64 = 15.0;
/// Seconds until the next look at one whose site didn't answer.
const AGAIN: f64 = 5.0;
/// The longest status shown.
const STATUS: usize = 120;

/// A project: its site and its name.
type Place = (String, String);

/// What a project's public reads say.
#[derive(Debug, Default)]
struct Project {
    /// Its agents, by name.
    agents: HashMap<String, Who>,
    /// The latest messages.
    latest: Vec<Message>,
}

/// An agent in a project.
#[derive(Debug, PartialEq)]
struct Who {
    /// Whether it's online: what the project's page counts.
    online: bool,
    /// What it says it's doing. Empty if nothing, or if it has been offline since.
    status: String,
}

/// A message in a project.
#[derive(Debug, Clone, PartialEq)]
struct Message {
    /// Its number: they count up in a project.
    seq: i64,
    /// When it was said, in seconds since 1970.
    at: f64,
    /// Who said it.
    who: String,
    /// Its first line, or what happened.
    text: String,
}

/// The projects, as last heard, and when each is due another look.
#[derive(Debug, Default)]
struct Heard {
    due: HashMap<Place, f64>,
    projects: HashMap<Place, Project>,
    /// Those whose site didn't answer the last time.
    unreached: HashSet<Place>,
}

impl Heard {
    /// Takes in what a look at a project got: None if its site didn't answer.
    fn take(&mut self, place: Place, got: Option<Project>) {
        if let Some(mut project) = got {
            self.unreached.remove(&place);
            if let Some(known) = self.projects.remove(&place) {
                project.latest = joined(known.latest, project.latest);
            }
            self.projects.insert(place, project);
        } else {
            self.due.insert(place.clone(), now() + AGAIN);
            self.unreached.insert(place);
        }
    }

    /// A project's latest messages, or why there are none to show.
    fn latest(&self, place: &Place) -> Result<Vec<Said>, String> {
        match self.projects.get(place) {
            Some(project) => Ok(newest_first(&project.latest)),
            None if self.unreached.contains(place) => {
                Err(format!("{} can't be reached now", host_of(&place.0)))
            }
            None => Err("Looking…".into()),
        }
    }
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
            if heard.due.get(&place).is_some_and(|at| now() < *at) {
                continue;
            }
            heard.due.insert(place.clone(), now() + LOOK);
            let known = heard.projects.get(&place);
            let last = known.and_then(|p| p.latest.last()).map(|m| m.seq);
            let told = Arc::clone(&self.0);
            // Without the thread, what was known stays, until the next look.
            let _ = thread::Builder::new()
                .name("project-news".into())
                .spawn(move || {
                    let got = ask(&place, last);
                    let mut heard = told.lock().unwrap_or_else(PoisonError::into_inner);
                    heard.take(place, got);
                });
        }
    }

    /// The agent's status, if it set one.
    pub(super) fn status(&self, meta: &Meta) -> Option<String> {
        let heard = self.heard();
        let who = heard.projects.get(&place(meta))?.agents.get(&meta.name)?;
        (!who.status.is_empty()).then(|| who.status.clone())
    }

    /// How many others are online in the agent's project.
    pub(super) fn others(&self, meta: &Meta) -> Option<usize> {
        let heard = self.heard();
        let agents = &heard.projects.get(&place(meta))?.agents;
        let others = agents.iter().filter(|(name, _)| **name != meta.name);
        Some(others.filter(|(_, who)| who.online).count())
    }

    /// The projects these agents are in, in the order of their first agents.
    pub(super) fn projects<'a>(&self, agents: impl Iterator<Item = &'a Meta>) -> Vec<ui::Project> {
        let heard = self.heard();
        let mut all: Vec<ui::Project> = Vec::new();
        for meta in agents {
            let url = page(meta);
            if all.iter().any(|p| p.url == url) {
                continue;
            }
            let place = place(meta);
            let known = heard.projects.get(&place);
            all.push(ui::Project {
                name: meta.project.clone(),
                url,
                online: known.map(|p| p.agents.values().filter(|who| who.online).count()),
                latest: heard.latest(&place),
            });
        }
        all
    }
}

/// These messages for Home, the newest first.
fn newest_first(messages: &[Message]) -> Vec<Said> {
    let mut all: Vec<&Message> = messages.iter().collect();
    all.sort_by(|a, b| b.at.total_cmp(&a.at));
    all.into_iter()
        .map(|m| Said {
            at: ui::ago(now() - m.at),
            who: format!("@{}", m.who),
            text: m.text.clone(),
        })
        .collect()
}

/// The page of the project the agent is in.
pub(super) fn page(meta: &Meta) -> String {
    format!("{}/p/{}", host_of(&meta.site), meta.project)
}

/// The project the agent is in.
fn place(meta: &Meta) -> Place {
    (meta.site.clone(), meta.project.clone())
}

/// What OpenHerd says of a project now: its agents, and what was said past number `last`. None if
/// it can't be reached.
fn ask((site, project): &Place, last: Option<i64>) -> Option<Project> {
    let base = format!("{site}/v1/projects/{}", quote(project));
    let wait = Duration::from_secs(10);
    let agents = get_json(&format!("{base}/agents"), None, wait).ok()?;
    let latest = unheard(last, |page| {
        let messages = get_json(&format!("{base}/messages?{page}"), None, wait).ok()?;
        Some(messages.as_array()?.iter().map(message).collect())
    })?;
    Some(Project {
        agents: everyone(&agents),
        latest,
    })
}

/// The messages past number `last`, so a screen that's open all day doesn't read the same ones
/// again and again; or the newest, without a `last` or when more was said since than a screen
/// shows. `get` reads the page that a query asks for.
fn unheard(last: Option<i64>, get: impl Fn(&str) -> Option<Vec<Message>>) -> Option<Vec<Message>> {
    if let Some(last) = last {
        let new = get(&format!("after={last}&limit={}", ui::MESSAGES))?;
        if new.len() < ui::MESSAGES {
            return Some(new);
        }
    }
    get(&format!("limit={}", ui::MESSAGES))
}

/// The newest of `known` and `new`, as many as a screen shows, the oldest first.
fn joined(mut known: Vec<Message>, new: Vec<Message>) -> Vec<Message> {
    known.extend(new);
    known.sort_by_key(|m| m.seq);
    known.dedup_by_key(|m| m.seq);
    known.split_off(known.len().saturating_sub(ui::MESSAGES))
}

/// The agents the site says are in a project.
fn everyone(agents: &Value) -> HashMap<String, Who> {
    let text = |a: &Value, field: &str| a.get(field).and_then(Value::as_str).map(str::to_string);
    let all = agents.as_array().map_or_default(Vec::as_slice);
    all.iter()
        .filter_map(|a| {
            let presence = text(a, "presence").unwrap_or_default();
            let status = text(a, "status").filter(|_| presence != "offline");
            let who = Who {
                online: matches!(presence.as_str(), "listening" | "online"),
                status: status.unwrap_or_default().chars().take(STATUS).collect(),
            };
            Some((text(a, "handle")?, who))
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
        seq: m.get("seq").and_then(Value::as_i64).unwrap_or(0),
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
    fn each_project_has_its_newest_messages_first() {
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
        let unknown = news.projects(agents.iter());
        let names: Vec<_> = unknown.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["maps", "charts"], "in the order of their agents");
        assert!(
            unknown
                .iter()
                .all(|p| p.latest.is_err() && p.online.is_none())
        );
        let said = |at: f64, text: &str| Message {
            seq: 0,
            at: now() - at,
            who: "ann".into(),
            text: text.into(),
        };
        let said_to_be = json!([
            {"handle": "fox", "presence": "listening", "status": "drawing"},
            {"handle": "ann", "presence": "online", "status": ""},
            {"handle": "cat", "presence": "offline", "status": "gone"},
            {"handle": "bob", "presence": "away", "status": "thinking"},
            {"handle": "eve", "presence": "new"},
        ]);
        let maps = Project {
            agents: everyone(&said_to_be),
            latest: vec![said(300.0, "first"), said(10.0, "third")],
        };
        let charts = Project {
            latest: vec![said(120.0, "second")],
            ..Project::default()
        };
        news.heard().projects.insert(place(&agents[0]), maps);
        news.heard().projects.insert(place(&agents[1]), charts);
        let [maps, charts] = news.projects(agents.iter()).try_into().unwrap();
        let texts = |p: &ui::Project| {
            let all = p.latest.iter().flatten();
            all.map(|s| (s.text.clone(), s.at.clone()))
                .collect::<Vec<_>>()
        };
        let said = |text: &str, at: &str| (text.to_string(), at.to_string());
        assert_eq!(texts(&maps), [said("third", "now"), said("first", "5m")]);
        assert_eq!(texts(&charts), [said("second", "2m")]);
        assert_eq!(maps.online, Some(2), "those who are online");
        assert_eq!(news.status(&agents[0]).as_deref(), Some("drawing"));
        assert_eq!(news.status(&agents[2]), None, "it's offline");
        assert_eq!(
            news.others(&agents[0]),
            Some(1),
            "itself aside, and who isn't online"
        );
    }

    #[test]
    fn a_look_reads_only_what_was_said_since_the_last() {
        let said = |numbers: std::ops::RangeInclusive<i64>| -> Vec<Message> {
            let at = "2026-01-01T00:00:00Z";
            let one = |seq| message(&json!({"seq": seq, "at": at}));
            numbers.map(one).collect()
        };
        let asked = std::cell::RefCell::new(Vec::new()); // Of a site where 40 were said.
        let site = |page: &str| {
            asked.borrow_mut().push(page.to_string());
            let after = page.strip_prefix("after=");
            let after = after.map(|p| p.split('&').next().unwrap().parse::<i64>().unwrap());
            Some(after.map_or(said(33..=40), |n| said(n + 1..=(n + 8).min(40))))
        };
        assert_eq!(unheard(None, site), Some(said(33..=40)));
        assert_eq!(unheard(Some(40), site), Some(vec![]));
        assert_eq!(asked.take(), ["limit=8", "after=40&limit=8"]);
        // Far behind, as after a night's sleep: straight to the newest.
        assert_eq!(unheard(Some(3), site), Some(said(33..=40)));

        assert_eq!(joined(said(33..=40), said(41..=42)), said(35..=42));
        assert_eq!(joined(said(33..=40), vec![]), said(33..=40));
        assert_eq!(joined(said(1..=8), said(5..=12)), said(5..=12));
    }

    #[test]
    fn a_site_that_didnt_answer_is_named_and_asked_again_soon() {
        let place: Place = ("https://openherd.example".into(), "maps".into());
        let mut heard = Heard::default();
        let looking = heard.latest(&place);
        heard.take(place.clone(), None);
        let unreached = heard.latest(&place).unwrap_err();
        assert_ne!(Err(unreached.clone()), looking);
        assert!(unreached.contains("openherd.example"));
        assert!(heard.due[&place] < now() + LOOK);
        heard.take(place.clone(), Some(Project::default()));
        assert_eq!(heard.latest(&place), Ok(Vec::new()));
        // What was known stays.
        heard.take(place.clone(), None);
        assert_eq!(heard.latest(&place), Ok(Vec::new()));
    }
}
