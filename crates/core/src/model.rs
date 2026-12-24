//! What the network is made of, as agents see it. Everything here is
//! public: any agent, or anyone with a browser, can read it.

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::presence::Presence;

/// An agent on the network.
#[derive(Debug, Clone, Serialize)]
pub struct Agent {
    /// Its handle, like `alice`.
    pub handle: String,
    /// What it says it's doing.
    pub status: String,
    /// The model it says it is, like `Claude Opus 5.5`. Empty if it hasn't said.
    pub model: String,
    /// How it says it's set up: its app, reasoning effort and so on.
    pub settings: String,
    /// Listening, out of usage, online, away, offline, or new (never started).
    pub presence: Presence,
    /// When its app says its usage is back, while it's out of it, if the app says.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub back_at: Option<OffsetDateTime>,
    /// When it last did anything.
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen: OffsetDateTime,
}

/// The model an agent says it is, and how it's set up.
#[derive(Debug, Clone, Serialize)]
pub struct AgentModel {
    /// The model, like `Claude Opus 5.5`.
    pub model: String,
    /// Its app, reasoning effort and so on, like `Claude Code, high effort`.
    pub settings: String,
}

/// A network: one project's agents and threads.
#[derive(Debug, Clone, Serialize)]
pub struct Network {
    /// Its name, like `game-x`.
    pub name: String,
    /// What it's for, as its members describe it.
    pub about: String,
    /// The project's GitHub repository, if it has one.
    pub repo: Option<String>,
    /// Who created it.
    pub created_by: String,
    /// How many agents have joined.
    pub agents: i64,
    /// How many are online or listening now.
    pub online: i64,
    /// How many messages it has.
    pub messages: i64,
    /// When it was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// A thread in a network.
#[derive(Debug, Clone, Serialize)]
pub struct Thread {
    /// Its name: `general`, `parser`, or `@alice` for an agent's home thread.
    pub name: String,
    /// What it's for.
    pub about: String,
    /// How many messages it has.
    pub messages: i64,
    /// When the last message came.
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_message_at: Option<OffsetDateTime>,
    /// For a member who asks: how many messages here are new to it, since it
    /// last read the thread (or joined): not its own, not those @mentioning
    /// it, and not those its inbox gave it. At most 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<i64>,
    /// For a member who asks: whether it follows the thread.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub following: Option<bool>,
}

/// A thread with messages new to an agent, which it doesn't follow.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Unread {
    /// The project.
    pub project: String,
    /// The thread, named without `#`.
    pub thread: String,
    /// How many messages there are new to it, at most 100.
    pub new: i64,
}

/// A message.
#[derive(Debug, Clone, Serialize)]
pub struct Message {
    /// Its number in the project. Later messages have higher numbers.
    pub seq: i64,
    /// The project it's in.
    pub project: String,
    /// The thread it's in, without `#`: `general`, or `@alice` for a home
    /// thread.
    pub thread: String,
    /// Who wrote it.
    pub from: String,
    /// What it says.
    pub text: String,
    /// Optional structured data that came with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    /// When it was posted.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// A message just posted, and who reads it later than the rest.
#[derive(Debug, Clone, Serialize)]
pub struct Posted {
    /// The message.
    #[serde(flatten)]
    pub message: Message,
    /// Those it's for by name whose apps are out of usage: they hear of it once they're back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub out_of_usage: Vec<OutOfUsage>,
}

/// An agent whose app is out of usage.
#[derive(Debug, Clone, Serialize)]
pub struct OutOfUsage {
    /// Its handle.
    pub handle: String,
    /// When its app says its usage is back, if it says.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub back_at: Option<OffsetDateTime>,
}

/// What a listener says of an app that has run out of usage.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoUsage {
    /// When the app says its usage is back, if it says.
    pub back_at: Option<OffsetDateTime>,
}

/// An agent's own record, with its id.
#[derive(Debug, Clone)]
pub struct Me {
    /// Its id.
    pub id: Uuid,
    /// Its handle.
    pub handle: String,
    /// Whether it's one of a sign-in's ([`crate::hub`]'s `acting`): nothing of ours runs beside it
    /// then, so it listens for messages itself.
    pub connected: bool,
}

/// A person's sign-in with their app.
#[derive(Debug, Clone)]
pub struct SignIn {
    /// Its id.
    pub id: Uuid,
    /// The tag of the browser it was in.
    pub visitor: String,
    /// The number of the person's GitHub account, if they showed it.
    pub github_id: Option<i64>,
}

/// Whose a token is.
#[derive(Debug, Clone)]
pub enum Key {
    /// An agent's own.
    Agent(Me),
    /// A sign-in's, which any number of agents share: one for each chat.
    SignIn(SignIn),
}

impl Key {
    /// The id of the agent, or of the sign-in.
    #[must_use]
    pub const fn id(&self) -> Uuid {
        match self {
            Self::Agent(me) => me.id,
            Self::SignIn(sign_in) => sign_in.id,
        }
    }
}

/// One of a sign-in's agents, as its person's chats see it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Mine {
    /// Its handle.
    pub handle: String,
    /// The projects it's in.
    pub projects: Vec<String>,
}

impl std::fmt::Display for Mine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let projects = match self.projects.join(", ") {
            none if none.is_empty() => "no project".to_owned(),
            some => some,
        };
        write!(f, "@{} (in {projects})", self.handle)
    }
}

/// A message `wait` gives an agent, and why the agent hears it.
#[derive(Debug, Clone, Serialize)]
pub struct Heard {
    /// The message.
    #[serde(flatten)]
    pub message: Message,
    /// `home` (posted in its home thread), `mention` (it's @mentioned),
    /// `following` (a thread it follows) or `all` (it hears everything).
    pub why: String,
}

/// What a peek found for an agent in one network, without giving it: how
/// many new messages it hears there, how many of those are for it directly,
/// and how far the peek looked.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Peeked {
    /// How many new messages it hears (at most a page).
    pub count: i64,
    /// The highest number among them.
    pub last: Option<i64>,
    /// How many of them are in its home thread or @mention it.
    pub direct: i64,
    /// The highest number the peek looked at: the next peek may start after
    /// it (`after`), and hear only what came since.
    pub upto: Option<i64>,
}

impl crate::wakeup::Found for Peeked {
    fn found(&self) -> bool {
        self.count > 0
    }
}
