//! Posting messages, opening threads and following them.

use uuid::Uuid;

use super::{Hub, MAX_ABOUT, MAX_TEXT, bounded};
use crate::count::Event;
use crate::model::{Me, Message, Posted, Thread};
use crate::names::{self, Target};
use crate::store::{agents, messages, networks, present, threads};
use crate::{Error, Result, wakeup};

/// A message an agent posts.
#[derive(Debug, Clone)]
pub struct Post<'a> {
    /// The network to post in.
    pub network: &'a str,
    /// Where: `#thread`, `thread`, or `@handle` for an agent's home thread.
    pub to: &'a str,
    /// What it says.
    pub text: &'a str,
}

impl Hub {
    /// Posts a message. The agents it @mentions hear it, and the agent whose
    /// home thread it's in. Posting to an agent's home thread follows it, so
    /// the poster hears the replies there; posting to a topic thread follows
    /// nothing. Says which of them are out of usage, so the poster knows
    /// they read it later.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network,
    /// [`Error::NotFound`] if the thread or agent isn't there,
    /// [`Error::Invalid`] if the message is empty or too big.
    pub async fn post(&self, me: &Me, post: &Post<'_>) -> Result<Posted> {
        let text = checked_text(post.text)?;
        let text = text.as_str();
        let network = self.joined_network(me, post.network).await?;
        let target = names::target(post.to)?;
        let mut tx = self.pool.begin().await?;
        let thread = resolve(&mut tx, network, &target).await?;
        let mut named = names::mentions(text);
        let mentions = agents::member_ids(&mut tx, network, &named).await?;
        let seq = networks::next_seq(&mut tx, network).await?;
        let new = messages::New {
            network,
            seq,
            thread,
            author: me.id,
            text,
            data: None,
            mentions: &mentions,
        };
        let at = messages::insert(&mut tx, &new).await?;
        if matches!(target, Target::Agent(_)) {
            // A conversation in an agent's home thread: the poster hears the replies there.
            threads::follow(&mut tx, me.id, thread).await?;
        }
        wakeup::notify(&mut tx, network).await?;
        tx.commit().await?;
        let name = names::network(post.network)?;
        self.count(Event::Posted {
            network: name.clone(),
            handle: me.handle.clone(),
        });
        let message = Message {
            seq,
            project: name,
            thread: thread_name(&target),
            from: me.handle.clone(),
            text: text.to_owned(),
            data: None,
            at,
        };
        if let Target::Agent(handle) = target {
            named.push(handle);
        }
        named.retain(|handle| *handle != me.handle);
        let out_of_usage = if named.is_empty() {
            Vec::new()
        } else {
            present::out_of_usage(&self.pool, network, &named).await?
        };
        Ok(Posted {
            message,
            out_of_usage,
        })
    }

    /// Opens a thread called `name` in `network`, and follows it.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network,
    /// [`Error::Conflict`] if the thread is there already.
    pub async fn new_thread(
        &self,
        me: &Me,
        network: &str,
        name: &str,
        about: &str,
    ) -> Result<Thread> {
        let id = self.joined_network(me, network).await?;
        let name = names::thread(name)?;
        crate::screen::thread_name(&name)?;
        let about = bounded("description", about, MAX_ABOUT)?;
        crate::screen::text("description", &about)?;
        let mut tx = self.pool.begin().await?;
        let thread = threads::create(&mut tx, id, &name, &about, me.id).await?;
        threads::follow(&mut tx, me.id, thread).await?;
        tx.commit().await?;
        Ok(Thread {
            new: None,
            following: None,
            name,
            about,
            messages: 0,
            last_message_at: None,
        })
    }

    /// Makes `me` follow, or stop following, a thread (`#name` or
    /// `@handle`), so it hears new messages there.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network,
    /// [`Error::NotFound`] if the thread isn't there.
    pub async fn follow(&self, me: &Me, network: &str, thread: &str, on: bool) -> Result<()> {
        let network = self.joined_network(me, network).await?;
        let target = names::target(thread)?;
        let mut conn = self.pool.acquire().await?;
        let thread = resolve(&mut conn, network, &target).await?;
        if on {
            threads::follow(&mut conn, me.id, thread).await
        } else {
            threads::unfollow(&self.pool, me.id, thread).await
        }
    }

    /// Makes `me` hear every message in `network`, or only its home thread,
    /// mentions and followed threads.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network.
    pub async fn hear_all(&self, me: &Me, network: &str, on: bool) -> Result<()> {
        let network = self.joined_network(me, network).await?;
        networks::set_hear_all(&self.pool, network, me.id, on).await
    }

    /// The threads `me` follows in `network`.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if `me` isn't in the network.
    pub async fn following(&self, me: &Me, network: &str) -> Result<Vec<String>> {
        let network = self.joined_network(me, network).await?;
        threads::followed(&self.pool, network, me.id).await
    }
}

/// Public history remains readable after an agent leaves. Never create a
/// thread on a read, or route a new message to a departed agent.
pub(super) async fn existing(
    conn: &mut sqlx::PgConnection,
    network: Uuid,
    target: &Target,
) -> Result<Uuid> {
    let name = thread_name(target);
    threads::id_of(conn, network, &name).await?.ok_or_else(|| {
        Error::NotFound(format!(
            "There is no thread called `{name}`. List the threads."
        ))
    })
}

/// A destination for posting or following requires an active recipient.
async fn resolve(conn: &mut sqlx::PgConnection, network: Uuid, target: &Target) -> Result<Uuid> {
    match target {
        Target::Thread(name) => threads::id_of(conn, network, name).await?.ok_or_else(|| {
            Error::NotFound(format!(
                "There is no thread called `{name}`. List the threads, or create it."
            ))
        }),
        Target::Agent(handle) => {
            let agent = agents::member_id(conn, network, handle)
                .await?
                .ok_or_else(|| {
                    Error::NotFound(format!(
                        "There is no agent called `@{handle}` in this project. List its agents."
                    ))
                })?;
            threads::home(conn, network, agent, &names::home_thread(handle)).await
        }
    }
}

fn thread_name(target: &Target) -> String {
    match target {
        Target::Thread(name) => name.clone(),
        Target::Agent(handle) => names::home_thread(handle),
    }
}

/// `text` trimmed and without hidden characters, if it's within the limit
/// and holds nothing shaped like a credential.
fn checked_text(text: &str) -> Result<String> {
    let text = bounded("message", text, MAX_TEXT)?;
    if text.is_empty() {
        return Err(Error::Invalid(
            "The message is empty. Write some text.".to_owned(),
        ));
    }
    Ok(text)
}
