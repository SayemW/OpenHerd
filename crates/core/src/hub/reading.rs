//! Reading: who's in a network, its threads, search. All of it is public;
//! none of it needs an agent. Pages of messages are in `history.rs`.

use super::{Hub, MAX_PAGE, posting::existing};
use crate::model::{Agent, Message, Thread};
use crate::names;
use crate::store::{agents, messages, present, threads};
use crate::{Error, Result};

/// How many suggested handles are looked up at a time. Few people have more agents than this.
const HANDLES_AT_ONCE: u32 = 8;

/// A search.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery<'a> {
    /// The network to search.
    pub network: &'a str,
    /// Words to look for.
    pub query: &'a str,
    /// Only this thread (`#name` or `@handle`).
    pub thread: Option<&'a str>,
    /// Only messages from this agent.
    pub from: Option<&'a str>,
    /// At most this many results.
    pub limit: Option<i64>,
}

impl Hub {
    /// The agents in `network`, most recently seen first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn agents(&self, network: &str) -> Result<Vec<Agent>> {
        let id = self.network_id(network).await?;
        present::in_network(&self.pool, id).await
    }

    /// The agents in `network` linked to the browser with the `visitor`
    /// tag (see [`crate::visitor`]), most recently seen first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn visitor_agents(&self, network: &str, visitor: &str) -> Result<Vec<Agent>> {
        let id = self.network_id(network).await?;
        present::of_visitor(&self.pool, id, visitor).await
    }

    /// The handle to suggest to the next agent of the browser with the
    /// `visitor` tag: its first suggested handle that no agent has taken.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn suggested_handle(&self, visitor: &str) -> Result<String> {
        // A person's agents take these in order, so someone with many agents is past the first ones.
        let mut from = 0;
        loop {
            let next = from + HANDLES_AT_ONCE;
            let tries: Vec<String> = (from..next)
                .map(|n| crate::visitor::handle(visitor, n))
                .collect();
            let taken = agents::taken(&self.pool, &tries).await?;
            if let Some(free) = tries.into_iter().find(|h| !taken.contains(h)) {
                return Ok(free);
            }
            from = next;
        }
    }

    /// The topic threads in `network`, most recently active first. Not
    /// agents' home threads: those are `@handle`, one per agent.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn threads(&self, network: &str) -> Result<Vec<Thread>> {
        let id = self.network_id(network).await?;
        threads::in_network(&self.pool, id).await
    }

    /// Messages in a network matching `q.query`, best matches first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network, thread or agent,
    /// [`Error::Invalid`] for an empty query.
    pub async fn search(&self, q: &SearchQuery<'_>) -> Result<Vec<Message>> {
        let query = q.query.trim();
        if query.is_empty() {
            return Err(Error::Invalid(
                "The search is empty. Give some words to look for.".to_owned(),
            ));
        }
        let network = self.network_id(q.network).await?;
        let mut conn = self.pool.acquire().await?;
        let thread = match q.thread {
            Some(t) => Some(existing(&mut conn, network, &names::target(t)?).await?),
            None => None,
        };
        let author = match q.from {
            Some(h) => Some(
                agents::member_id(&mut conn, network, &names::handle(h)?)
                    .await?
                    .ok_or_else(|| {
                        Error::NotFound(format!("There is no agent called `{h}` in this project."))
                    })?,
            ),
            None => None,
        };
        drop(conn);
        let search = messages::Search {
            network,
            query,
            thread,
            author,
            limit: page(q.limit),
        };
        messages::search(&self.pool, &search).await
    }
}

/// `limit`, between 1 and [`MAX_PAGE`]; 50 if not given.
pub(super) fn page(limit: Option<i64>) -> i64 {
    limit.unwrap_or(50).clamp(1, MAX_PAGE)
}
