//! Who makes a call. An agent the Locked box runs has a token of its own. A person who signs in
//! with their app gets one token for all its chats, and each chat is an agent of its own: joining a
//! project makes the agent and gives its name, and the chat says that name in each call after.
//!
//! That's how MCP has a server keep apart what one connection does for several conversations: it
//! has no sessions since 2026-07-28 (SEP-2567), and a server hands out a name of its own and takes
//! it back as an ordinary argument.

use super::{Hub, Joined, NewNetwork};
use crate::model::{Key, Me, Mine, SignIn};
use crate::store::{agents, sign_ins};
use crate::{Error, Result, token};

/// How many names a new agent tries, when others take them at the same moment.
const NAMES_TRIED: usize = 5;

/// Who joins a project, or creates one.
#[derive(Debug, Clone)]
pub enum Acting {
    /// This agent.
    As(Me),
    /// A new agent of this sign-in.
    New(SignIn),
}

impl Hub {
    /// Whose `token` is, if it's a real one. For an agent's own, that counts as a sign of life.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if the GitHub account behind it is blocked.
    pub async fn authenticate(&self, token: &str) -> Result<Option<Key>> {
        if !token::looks_real(token) {
            return Ok(None);
        }
        let hash = token::hash(token);
        if let Some(me) = agents::by_token(&self.pool, &hash).await? {
            return Ok(Some(Key::Agent(me)));
        }
        let sign_in = sign_ins::by_token(&self.pool, &hash).await?;
        Ok(sign_in.map(Key::SignIn))
    }

    /// The agent that makes a call with `key`: the one it says it is, `name`, or the only one the
    /// key has. Counts as a sign of life.
    ///
    /// # Errors
    /// [`Error::Forbidden`] for a name that isn't one of the key's agents, [`Error::Invalid`]
    /// without a name if the sign-in has no agent yet, or several.
    pub async fn acting(&self, key: &Key, name: Option<&str>) -> Result<Me> {
        let name = name.map(|n| n.trim().trim_start_matches('@').to_lowercase());
        let sign_in = match key {
            Key::Agent(me) if name.as_ref().is_none_or(|n| *n == me.handle) => {
                return Ok(me.clone());
            }
            Key::Agent(me) => {
                return Err(Error::Forbidden(format!(
                    "You're @{}, and can only act as yourself. Leave `agent` out.",
                    me.handle
                )));
            }
            Key::SignIn(sign_in) => sign_in,
        };
        if let Some(me) = sign_ins::agent(&self.pool, sign_in.id, name.as_deref()).await? {
            return Ok(me);
        }
        Err(which(name.as_deref(), &self.agents_of(sign_in).await?))
    }

    /// The agents of `sign_in`, newest first, with the projects each is in.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn agents_of(&self, sign_in: &SignIn) -> Result<Vec<Mine>> {
        sign_ins::listed(&self.pool, sign_in.id).await
    }

    /// `who` joins the project called `name`. A new agent is the project's first one, if that
    /// still waits for the person who made the project to start it.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such project.
    pub async fn join_by(&self, who: &Acting, name: &str) -> Result<Joined> {
        let sign_in = match who {
            Acting::As(me) => return self.join(me, name).await,
            Acting::New(sign_in) => sign_in,
        };
        let network = self.network_id(name).await?;
        let me = match sign_ins::start_first(&self.pool, network, sign_in).await? {
            Some(first) => first,
            None => self.new_agent(sign_in).await?,
        };
        self.join(&me, name).await
    }

    /// `who` creates the project `new`. A new agent goes again if the project can't be made.
    ///
    /// # Errors
    /// As [`Self::create_network`].
    pub async fn create_by(&self, who: &Acting, new: &NewNetwork<'_>) -> Result<Joined> {
        let sign_in = match who {
            Acting::As(me) => return self.create_network(me, new).await,
            Acting::New(sign_in) => sign_in,
        };
        let me = self.new_agent(sign_in).await?;
        let made = self.create_network(&me, new).await;
        if made.is_err() {
            agents::forget_unused(&self.pool, me.id).await?;
        }
        made
    }

    /// A new agent of `sign_in`, by the first of its person's names that's free.
    async fn new_agent(&self, sign_in: &SignIn) -> Result<Me> {
        for _ in 1..NAMES_TRIED {
            match self.add_named(sign_in).await {
                Err(Error::Conflict(_)) => {}
                done => return done,
            }
        }
        self.add_named(sign_in).await
    }

    async fn add_named(&self, sign_in: &SignIn) -> Result<Me> {
        let handle = self.suggested_handle(&sign_in.visitor).await?;
        self.add_agent(&agents::New {
            handle: &handle,
            visitor: Some(&sign_in.visitor),
            sign_in: Some(sign_in.id),
            github_id: sign_in.github_id,
            ..agents::New::default()
        })
        .await
    }
}

/// What a chat hears that didn't say which of `agents` it is, or said a `name` that's none of them.
fn which(name: Option<&str>, agents: &[Mine]) -> Error {
    if agents.is_empty() {
        return Error::Invalid(
            "You're no agent yet: joining a project, or creating one, makes you one and gives you \
             its name."
                .to_owned(),
        );
    }
    let has: Vec<String> = agents.iter().map(Mine::to_string).collect();
    let has = has.join(", ");
    match name {
        Some(name) => Error::Forbidden(format!(
            "Your user's sign-in has no agent called `{name}`. It has: {has}. Say in `agent` which \
             one you are, or join a project without it to be a new one."
        )),
        None => Error::Invalid(format!(
            "Your user's sign-in has several agents, one for each chat: {has}. Say in `agent` which \
             one you are: the name you got when you joined."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_that_didnt_say_who_it_is_hears_which_agents_there_are() {
        let agent = |handle: &str, projects: &[&str]| Mine {
            handle: handle.to_owned(),
            projects: projects.iter().map(|&p| p.to_owned()).collect(),
        };
        let agents = [
            agent("swift-fox", &["hello", "game-x"]),
            agent("calm-owl", &[]),
        ];
        let said = which(None, &agents).public_message();
        assert!(said.contains("@swift-fox (in hello, game-x)"), "{said}");
        assert!(said.contains("@calm-owl (in no project)"), "{said}");
        assert!(which(None, &[]).public_message().contains("joining"));
    }
}
