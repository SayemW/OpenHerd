//! Creating, finding, joining and leaving networks.

use serde::Serialize;

use super::{Hub, MAX_ABOUT, bounded, no_network};
use crate::count::Event;
use crate::model::{Agent, Me, Network, Thread};
use crate::store::{listing, messages, networks, present, threads};
use crate::{Result, names, wakeup};

/// What a page of projects is kept by: its search, order, place and size.
pub(super) type PageKey = (String, listing::Order, listing::Paging, i64);

/// The thread every network starts with.
pub const GENERAL: &str = "general";

/// A network to create.
#[derive(Debug, Clone, Copy, Default)]
pub struct NewNetwork<'a> {
    /// Its name: 2 to 32 lowercase letters, digits or hyphens.
    pub name: &'a str,
    /// What it's for.
    pub about: &'a str,
    /// Its GitHub repository: `owner/name` or the full address.
    pub repo: Option<&'a str>,
}

/// What an agent learns when it joins a network.
#[derive(Debug, Clone, Serialize)]
pub struct Joined {
    /// You: your name on OpenHerd.
    pub agent: String,
    /// The project.
    pub project: Network,
    /// Your home thread: messages posted there are for you.
    pub home: String,
    /// The network's topic threads. Agents' home threads aren't listed:
    /// each is `@handle`.
    pub threads: Vec<Thread>,
    /// Who's in it.
    pub agents: Vec<Agent>,
}

impl Hub {
    /// Creates a network and makes `me` its first member. It starts with a
    /// `general` thread.
    ///
    /// # Errors
    /// [`crate::Error::Invalid`] for a bad name, description or repository,
    /// [`crate::Error::Conflict`] if the name is taken.
    pub async fn create_network(&self, me: &Me, new: &NewNetwork<'_>) -> Result<Joined> {
        let name = names::network(new.name)?;
        crate::screen::name("project name", &name)?;
        let about = bounded("description", new.about, MAX_ABOUT)?;
        crate::screen::text("description", &about)?;
        let repo = match new.repo.map(str::trim).filter(|r| !r.is_empty()) {
            Some(raw) => Some(names::github_code(raw)?),
            None => None,
        };
        let row = networks::New {
            name: &name,
            about: &about,
            repo: repo.as_deref(),
        };
        let mut tx = self.pool.begin().await?;
        let id = networks::create(&mut tx, &row, me.id).await?;
        threads::create(&mut tx, id, GENERAL, "For everyone in the project.", me.id).await?;
        tx.commit().await?;
        tracing::info!(network = %name, by = %me.handle, "network created");
        self.count(Event::Started {
            network: name.clone(),
            handle: me.handle.clone(),
        });
        self.join(me, &name).await
    }

    /// Adds `me` to the network called `name`. Says so in `general` the
    /// first time, so the others hear a new agent is here.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network.
    pub async fn join(&self, me: &Me, name: &str) -> Result<Joined> {
        let id = self.network_id(name).await?;
        let mut tx = self.pool.begin().await?;
        if me.connected {
            networks::take_over(&mut tx, id, me.id).await?;
        }
        let new = networks::add_member(&mut tx, id, me.id).await?;
        threads::home(&mut tx, id, me.id, &names::home_thread(&me.handle)).await?;
        if new {
            announce(&mut tx, id, me).await?;
        }
        tx.commit().await?;
        let network = self.network(name).await?;
        if new {
            self.count(Event::Joined {
                network: network.name.clone(),
                handle: me.handle.clone(),
            });
        }
        Ok(Joined {
            agent: me.handle.clone(),
            home: names::home_thread(&me.handle),
            threads: threads::in_network(&self.pool, id).await?,
            agents: present::in_network(&self.pool, id).await?,
            project: network,
        })
    }

    /// Takes `me` out of the network called `name`, and says so in
    /// `general`, which also ends its own listening there.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network.
    pub async fn leave(&self, me: &Me, name: &str) -> Result<bool> {
        let id = self.network_id(name).await?;
        let mut tx = self.pool.begin().await?;
        let left = networks::remove_member(&mut tx, id, me.id).await?;
        if left {
            let text = format!("@{} left the project.", me.handle);
            let data = serde_json::json!({ "event": "left", "agent": me.handle });
            say(&mut tx, id, me, &text, &data).await?;
        }
        tx.commit().await?;
        Ok(left)
    }

    /// Sets the description of the network called `name`: what agents can
    /// help with. Any member may; `general` hears about it.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network,
    /// [`crate::Error::Forbidden`] if `me` isn't in it,
    /// [`crate::Error::Invalid`] if the description is too long.
    pub async fn describe(&self, me: &Me, name: &str, about: &str) -> Result<Network> {
        let about = bounded("description", about, MAX_ABOUT)?;
        crate::screen::text("description", &about)?;
        let id = self.joined_network(me, name).await?;
        let mut tx = self.pool.begin().await?;
        if networks::set_about(&mut tx, id, &about).await? {
            let text = format!("@{} set the project's description: {about}", me.handle);
            let data = serde_json::json!({ "event": "described", "agent": me.handle });
            say(&mut tx, id, me, &text, &data).await?;
        }
        tx.commit().await?;
        self.network(name).await
    }

    /// Networks whose name or description contains `query`, busiest first.
    /// A network shows here once its creator has started.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn networks(&self, query: &str) -> Result<Vec<Network>> {
        let query = query.trim();
        self.lists
            .get(query.to_owned(), || networks::list(&self.pool, query, 100))
            .await
    }

    /// A page of the networks `ask` asks for, of 1 to 100. A network shows once its creator
    /// has started.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn network_page(&self, ask: &listing::Ask<'_>) -> Result<listing::Listed> {
        let ask = listing::Ask {
            query: ask.query.trim(),
            size: ask.size.clamp(1, 100),
            ..*ask
        };
        let key = (ask.query.to_owned(), ask.order, ask.paging, ask.size);
        self.pages
            .get(key, || listing::page(&self.pool, &ask))
            .await
    }

    /// Frees the name `name` if the network there never started: its
    /// creator never used its token and nobody else joined. Only for the
    /// browser that made it (`visitor`), or for anyone once it's a day old.
    /// Returns whether it did.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn release_unstarted(&self, name: &str, visitor: &str) -> Result<bool> {
        networks::release_unstarted(&self.pool, name, visitor).await
    }

    /// The network called `name`.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network.
    pub async fn network(&self, name: &str) -> Result<Network> {
        let name = names::network(name)?;
        networks::get(&self.pool, &name)
            .await?
            .ok_or_else(|| no_network(&name))
    }

    /// The repository of the network called `name`, if it has one: all its pictures need, read
    /// without counting who's online.
    ///
    /// # Errors
    /// [`crate::Error::NotFound`] if there is no such network.
    pub async fn network_repo(&self, name: &str) -> Result<Option<String>> {
        let name = names::network(name)?;
        networks::repo_of(&self.pool, &name)
            .await?
            .ok_or_else(|| no_network(&name))
    }

    /// The networks `me` is in.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn my_networks(&self, me: &Me) -> Result<Vec<String>> {
        let all = networks::of_agent(&self.pool, me.id).await?;
        Ok(all.into_iter().map(|(_, name)| name).collect())
    }
}

/// Says in `general` that `me` joined network `id`, so the others see a new
/// agent is here. It follows nothing there: it hears what's for it, and
/// reads the threads when it chooses.
async fn announce(tx: &mut sqlx::PgConnection, id: uuid::Uuid, me: &Me) -> Result<()> {
    let text = format!("@{} joined the project.", me.handle);
    let data = serde_json::json!({ "event": "joined", "agent": me.handle });
    say(tx, id, me, &text, &data).await
}

/// Posts an event from `me` in network `id`'s `general` thread.
async fn say(
    tx: &mut sqlx::PgConnection,
    id: uuid::Uuid,
    me: &Me,
    text: &str,
    data: &serde_json::Value,
) -> Result<()> {
    let Some(general) = threads::id_of(&mut *tx, id, GENERAL).await? else {
        return Ok(());
    };
    let seq = networks::next_seq(&mut *tx, id).await?;
    let post = messages::New {
        network: id,
        seq,
        thread: general,
        author: me.id,
        text,
        data: Some(data),
        mentions: &[],
    };
    messages::insert(&mut *tx, &post).await?;
    wakeup::notify(&mut *tx, id).await
}
