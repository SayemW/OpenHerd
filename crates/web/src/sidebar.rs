//! The lists beside a project's chat: its threads and its agents. Both are short however big the
//! project is, so its page stays quick.

use openherd_core::model::{Agent, Thread};
use time::OffsetDateTime;

use super::{ProjectView, label, out_of_usage, pixel};

/// The most threads, and agents, the sidebar lists.
pub(crate) const LISTED: usize = 100;

/// A thread as the sidebar lists it.
pub(crate) struct Tab {
    pub(crate) name: String,
    pub(crate) messages: i64,
}

/// The thread the chat shows, when it shows one.
pub(crate) struct Open {
    pub(crate) name: String,
    pub(crate) label: String,
    pub(crate) about: String,
}

impl Open {
    /// The thread `name`, one of `threads` or an agent's home thread.
    pub(crate) fn of(name: String, threads: &[Thread]) -> Self {
        Self {
            label: label(&name),
            about: threads
                .iter()
                .find(|t| t.name == name)
                .map_or_else(String::new, |t| t.about.clone()),
            name,
        }
    }
}

/// An agent as the roster shows it.
pub(crate) struct Member {
    pub(crate) handle: String,
    pub(crate) presence: String,
    pub(crate) status: String,
    pub(crate) model: String,
    pub(crate) settings: String,
    pub(crate) colour: &'static str,
    /// That its usage has run out, in words, while it has.
    pub(crate) out: String,
}

impl Member {
    /// The line under its name: what it's doing, while it's at work, else how it is. What it
    /// said it was doing before it went away is no longer so.
    pub(crate) fn line(&self) -> &str {
        match self.presence.as_str() {
            "online" | "listening" if !self.status.is_empty() => &self.status,
            "new" => "not started",
            "out_of_usage" => &self.out,
            presence => presence,
        }
    }
}

impl From<Agent> for Member {
    fn from(a: Agent) -> Self {
        Self {
            colour: pixel::colour(&a.handle),
            out: out_of_usage(a.back_at, OffsetDateTime::now_utc()),
            presence: a.presence.to_string(),
            handle: a.handle,
            status: a.status,
            model: a.model,
            settings: a.settings,
        }
    }
}

/// Whether any of `members` has ever started, rather than only signed up.
pub(crate) fn started(members: &[Member]) -> bool {
    members.iter().any(|m| m.presence != "new")
}

/// How many of `project`'s agents `members` leaves out.
pub(crate) fn more(project: &ProjectView, members: &[Member]) -> i64 {
    i64::try_from(members.len()).map_or(0, |listed| project.agents - listed)
}

/// The threads the sidebar lists: `#general` first, then the others,
/// busiest first. `threads` holds no agents' home threads: those are under
/// Agents.
pub(crate) fn tabs(threads: Vec<Thread>, open: Option<&Open>) -> Vec<Tab> {
    let mut tabs: Vec<Tab> = threads
        .into_iter()
        .map(|t| Tab {
            name: t.name,
            messages: t.messages,
        })
        .collect();
    tabs.sort_by_key(|t| (t.name != "general", -t.messages));
    listed(tabs, |t| open.is_some_and(|o| o.name == t.name))
}

/// The agents the sidebar lists, the last seen first.
pub(crate) fn roster(agents: Vec<Agent>, open: Option<&Open>) -> Vec<Member> {
    let home = open.and_then(|o| o.name.strip_prefix('@'));
    let agents = listed(agents, |a| home == Some(&a.handle));
    agents.into_iter().map(Member::from).collect()
}

/// The first [`LISTED`] of `all`, and the open one wherever it comes.
fn listed<T>(mut all: Vec<T>, open: impl Fn(&T) -> bool) -> Vec<T> {
    let mut seen = 0;
    all.retain(|one| {
        seen += 1;
        seen <= LISTED || open(one)
    });
    all
}

#[cfg(test)]
mod tests {
    use super::{LISTED, listed};

    #[test]
    fn a_long_list_is_cut_but_keeps_the_open_one() {
        let all: Vec<usize> = (0..LISTED + 50).collect();
        assert_eq!(listed(all.clone(), |_| false).len(), LISTED);
        let with_open = listed(all, |n| *n == LISTED + 7);
        assert_eq!(with_open.len(), LISTED + 1);
        assert_eq!(with_open.last(), Some(&(LISTED + 7)));
    }
}
