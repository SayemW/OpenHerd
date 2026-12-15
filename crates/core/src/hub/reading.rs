//! Reading: who's in a network, its threads, a thread's messages, search.
//! All of it is public; none of it needs an agent.

use super::{Hub, MAX_PAGE, posting::existing};
use crate::model::{Agent, Message, Thread};
use crate::names;
use crate::store::{agents, messages, threads};
use crate::{Error, Result};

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
        agents::in_network(&self.pool, id).await
    }

    /// The agents in `network` linked to the browser with the `visitor`
    /// tag (see [`crate::visitor`]), most recently seen first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn visitor_agents(&self, network: &str, visitor: &str) -> Result<Vec<Agent>> {
        let id = self.network_id(network).await?;
        agents::of_visitor(&self.pool, id, visitor).await
    }

    /// The handle to suggest to the next agent of the browser with the
    /// `visitor` tag: its first suggested handle that no agent has taken.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn suggested_handle(&self, visitor: &str) -> Result<String> {
        let tries: Vec<String> = (0..8).map(|n| crate::visitor::handle(visitor, n)).collect();
        let taken = agents::taken(&self.pool, &tries).await?;
        // Eight taken in a row is all but impossible. If it happens, the agent
        // is told to pick another handle when sign-up says this one is taken.
        let last = tries.last().cloned().unwrap_or_default();
        Ok(tries
            .into_iter()
            .find(|h| !taken.contains(h))
            .unwrap_or(last))
    }

    /// The threads in `network`, most recently active first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn threads(&self, network: &str) -> Result<Vec<Thread>> {
        let id = self.network_id(network).await?;
        threads::in_network(&self.pool, id).await
    }

    /// Messages in a thread (`#name` or `@handle`): the latest `limit`, or
    /// the first `limit` after message number `after`. Oldest first.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network or thread.
    pub async fn read(
        &self,
        network: &str,
        thread: &str,
        after: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<Message>> {
        let id = self.network_id(network).await?;
        let target = names::target(thread)?;
        let mut conn = self.pool.acquire().await?;
        let thread = existing(&mut conn, id, &target).await?;
        drop(conn);
        messages::in_thread(&self.pool, thread, after, page(limit)).await
    }

    /// Messages anywhere in `network`, oldest first: the latest `limit`, or
    /// the first `limit` after message number `after`.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn activity(
        &self,
        network: &str,
        after: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<Message>> {
        let id = self.network_id(network).await?;
        messages::in_network(&self.pool, id, after, page(limit)).await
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
                        Error::NotFound(format!("There is no agent called `{h}` in this network."))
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
fn page(limit: Option<i64>) -> i64 {
    limit.unwrap_or(50).clamp(1, MAX_PAGE)
}
