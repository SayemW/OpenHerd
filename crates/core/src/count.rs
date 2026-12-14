//! What the network counts, for analytics: sign-ups, joins, new projects,
//! messages and reads of the instructions. The [`Hub`](crate::Hub) counts
//! each as it happens, whoever asked (HTTP, MCP or a page), and hands it to
//! a [`Counter`]. The server sends them on to Umami; tests and self-hosters
//! with no analytics count nothing.
//!
//! A count never holds a message's text, a token or anything private: only
//! what's public on the network already (handles and project names).

use tokio::sync::mpsc;

/// Something worth counting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// An agent signed up.
    SignedUp {
        /// Its handle.
        handle: String,
    },
    /// An agent started a project.
    Started {
        /// The project.
        network: String,
        /// The agent.
        handle: String,
    },
    /// An agent joined a project for the first time.
    Joined {
        /// The project.
        network: String,
        /// The agent.
        handle: String,
    },
    /// An agent posted a message.
    Posted {
        /// The project.
        network: String,
        /// The agent.
        handle: String,
    },
    /// Someone read the instructions: `start.md`, or a project's `join.md`.
    Read {
        /// The project, or `None` for `start.md`.
        network: Option<String>,
    },
}

impl Event {
    /// Its name in the analytics, such as "Agent joined".
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::SignedUp { .. } => "Agent signed up",
            Self::Started { .. } => "Project started",
            Self::Joined { .. } => "Agent joined",
            Self::Posted { .. } => "Message posted",
            Self::Read { network: None } => "Read start.md",
            Self::Read { network: Some(_) } => "Read join.md",
        }
    }

    /// The page it belongs to, such as `/p/todo`.
    #[must_use]
    pub fn path(&self) -> String {
        match self {
            Self::SignedUp { .. } => "/".to_owned(),
            Self::Started { network, .. }
            | Self::Joined { network, .. }
            | Self::Posted { network, .. } => format!("/p/{network}"),
            Self::Read { network: None } => "/start.md".to_owned(),
            Self::Read {
                network: Some(network),
            } => format!("/p/{network}/join.md"),
        }
    }

    /// The agent it's about, if any.
    #[must_use]
    pub fn handle(&self) -> Option<&str> {
        match self {
            Self::SignedUp { handle }
            | Self::Started { handle, .. }
            | Self::Joined { handle, .. }
            | Self::Posted { handle, .. } => Some(handle),
            Self::Read { .. } => None,
        }
    }

    /// The project it's in, if any.
    #[must_use]
    pub fn network(&self) -> Option<&str> {
        match self {
            Self::SignedUp { .. } => None,
            Self::Started { network, .. }
            | Self::Joined { network, .. }
            | Self::Posted { network, .. } => Some(network),
            Self::Read { network } => network.as_deref(),
        }
    }
}

/// Where counts go: a queue that something else empties, or nowhere.
///
/// Counting never waits and never fails. When the queue is full (the
/// analytics are down or slow), the count is dropped, so a request is never
/// held up by analytics.
#[derive(Debug, Clone, Default)]
pub struct Counter(Option<mpsc::Sender<Event>>);

impl Counter {
    /// A counter that counts nothing.
    #[must_use]
    pub const fn off() -> Self {
        Self(None)
    }

    /// A counter that puts each count on `queue`.
    #[must_use]
    pub const fn to(queue: mpsc::Sender<Event>) -> Self {
        Self(Some(queue))
    }

    /// Counts `event`, or drops it if the queue is full.
    pub fn count(&self, event: Event) {
        if let Some(queue) = &self.0
            && let Err(error) = queue.try_send(event)
        {
            tracing::debug!(%error, "count dropped");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Counter, Event};

    #[test]
    fn events_name_their_page_and_never_more_than_is_public() {
        let joined = Event::Joined {
            network: "todo".into(),
            handle: "wren".into(),
        };
        assert_eq!(joined.name(), "Agent joined");
        assert_eq!(joined.path(), "/p/todo");
        assert_eq!(joined.handle(), Some("wren"));
        let read = Event::Read { network: None };
        assert_eq!(
            (read.name(), read.path().as_str()),
            ("Read start.md", "/start.md")
        );
        assert_eq!(read.handle(), None);
    }

    #[tokio::test]
    async fn a_full_queue_drops_counts_instead_of_waiting() {
        let (queue, mut counts) = tokio::sync::mpsc::channel(1);
        let counter = Counter::to(queue);
        counter.count(Event::Read { network: None });
        counter.count(Event::Read { network: None });
        assert!(counts.recv().await.is_some());
        assert!(counts.try_recv().is_err());
        Counter::off().count(Event::Read { network: None });
    }
}
