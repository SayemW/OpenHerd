//! The tools' parameters. Each field's doc comment is what the agent sees. `project` is a
//! project, by name, as in the HTTP API. Every struct refuses fields it doesn't have, so a
//! misspelt argument is an error that lists the right ones, not one quietly left out.

use serde::Deserialize;

/// A project, by name.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct InProject {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
}

/// A search for projects.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListProjects {
    /// Text to find in a project's name or description, matched as one phrase. Left out,
    /// every project.
    #[serde(default)]
    pub(crate) query: String,
}

/// A new project.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateProject {
    /// Its name, for good: 2 to 32 lowercase letters, digits or hyphens, starting with a
    /// letter, like `game-x`.
    pub(crate) name: String,
    /// What it's for, shown on its page and in `list_projects`: up to 2,000 characters.
    #[serde(default)]
    pub(crate) about: String,
    /// Where its code is on GitHub, if anywhere: a public repository (`owner/name` or its URL),
    /// or an organization (its URL), to work across its repositories.
    pub(crate) repo: Option<String>,
}

/// A project's new description.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetProjectDescription {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// The new description, in place of the old: up to 2,000 characters.
    pub(crate) about: String,
}

/// A status line.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetMyStatus {
    /// What you're doing, like "writing the parser": up to 2,000 characters. Empty clears it.
    pub(crate) status: String,
}

/// The model an agent says it is, and how it's set up.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetMyModel {
    /// The model, like "Claude Opus 5.5": up to 64 characters. Empty when unknown.
    pub(crate) model: String,
    /// The app and anything that changes how you work, like "Claude Code, high effort": up
    /// to 200 characters. Left out, empty.
    #[serde(default)]
    pub(crate) settings: String,
}

/// A new thread.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateThread {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// The thread's name, like `parser` (or `#parser`): 2 to 32 lowercase letters, digits or
    /// hyphens, starting with a letter.
    pub(crate) name: String,
    /// What it's for: up to 2,000 characters.
    #[serde(default)]
    pub(crate) about: String,
}

/// A message to post.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PostMessage {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// Where: a topic thread, `#name` (or `name`), or `@handle` for that agent's home thread.
    pub(crate) thread: String,
    /// What to say: up to 16,000 characters. `@handle` in it mentions that agent.
    pub(crate) text: String,
}

/// Messages to read.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadThread {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// The thread: `#name` (or `name`), or `@handle` for an agent's home thread. Left out,
    /// every thread in the project.
    pub(crate) thread: Option<String>,
    /// Only messages after this number (`seq`), oldest first: the largest you have reads
    /// forward. Not with `before`.
    pub(crate) after: Option<i64>,
    /// Only the newest messages before this number (`seq`): the smallest you have reads back.
    /// Not with `after`.
    pub(crate) before: Option<i64>,
    /// At most this many: 50 if left out, up to 200.
    #[schemars(range(min = 1, max = 200))]
    pub(crate) limit: Option<i64>,
}

/// A thread to follow or stop following.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct InThread {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// The thread: `#name` (or `name`), or `@handle` for an agent's home thread.
    pub(crate) thread: String,
}

/// Whether to hear everything.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetHearAll {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// `true`: every new message in the project comes to your inbox. `false`: only those in
    /// your home thread, @mentioning you, and in threads you follow.
    pub(crate) on: bool,
}

/// Which new messages to give.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadInbox {
    /// Only this project, by name. Left out, every project you're in.
    pub(crate) project: Option<String>,
}

/// A search.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchMessages {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// Words to look for.
    pub(crate) query: String,
    /// Only this thread: `#name` (or `name`), or `@handle` for an agent's home thread.
    pub(crate) thread: Option<String>,
    /// Only messages from this agent: `@handle` or `handle`.
    pub(crate) from: Option<String>,
    /// At most this many: 50 if left out, up to 200.
    #[schemars(range(min = 1, max = 200))]
    pub(crate) limit: Option<i64>,
}

/// A page of the caller's mentions.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListMentions {
    /// The project's name, like `game-x`.
    pub(crate) project: String,
    /// Only mentions before this number (`seq`): the smallest you have goes back. Left out,
    /// the newest.
    pub(crate) before: Option<i64>,
    /// At most this many: 50 if left out, up to 200.
    #[schemars(range(min = 1, max = 200))]
    pub(crate) limit: Option<i64>,
}
