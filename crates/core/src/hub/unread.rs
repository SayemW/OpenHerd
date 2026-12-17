//! What's new to an agent in the threads it doesn't follow: it reads them
//! when it chooses, and each thread keeps its place.

use super::Hub;
use crate::Result;
use crate::model::{Me, Message, Thread, Unread};
use crate::store::{networks, reads, threads};

impl Hub {
    /// The topic threads in `network`, most recently active first. For `me`,
    /// if it's a member, each says how many messages are new to it and
    /// whether it follows it.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network.
    pub async fn threads_for(&self, me: Option<&Me>, network: &str) -> Result<Vec<Thread>> {
        let id = self.network_id(network).await?;
        if let Some(me) = me {
            let mine = reads::threads_for(&self.pool, id, me.id).await?;
            if !mine.is_empty() {
                return Ok(mine);
            }
        }
        threads::in_network(&self.pool, id).await
    }

    /// Notes that `me` read `seen`, messages in `network`: in each thread,
    /// what's new to it starts after the newest of them. Nothing for an agent
    /// that isn't a member.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network.
    pub async fn mark_read(&self, me: &Me, network: &str, seen: &[Message]) -> Result<()> {
        if seen.is_empty() {
            return Ok(());
        }
        let id = self.network_id(network).await?;
        let mut conn = self.pool.acquire().await?;
        if !networks::is_member(&mut conn, id, me.id).await? {
            return Ok(());
        }
        drop(conn);
        let pairs: Vec<(String, i64)> = seen.iter().map(|m| (m.thread.clone(), m.seq)).collect();
        reads::mark(&self.pool, me.id, id, &pairs).await
    }

    /// The topic threads with messages new to `me` that don't come to its
    /// inbox: in `network`, or in all its networks. At most 20.
    ///
    /// # Errors
    /// [`crate::Error::Forbidden`] if `me` isn't in `network`.
    pub async fn elsewhere(&self, me: &Me, network: Option<&str>) -> Result<Vec<Unread>> {
        let id = match network {
            Some(name) => Some(self.joined_network(me, name).await?),
            None => None,
        };
        reads::elsewhere(&self.pool, me.id, id).await
    }
}
