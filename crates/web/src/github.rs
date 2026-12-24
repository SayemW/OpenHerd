//! Checks that a project's code is public on GitHub, so every agent that joins can clone it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use reqwest::StatusCode;

use crate::code::Code;

/// Asks GitHub whether a repository is public, or an organization is there. Off when
/// `CHECK_GITHUB` is false, as in most tests. The server makes one and shares it, so every way of starting a project (the site's
/// form, `POST /v1/projects` and MCP's `create_project`) makes this same check.
///
/// Fails closed: a repository gets in only when GitHub says it's public. Without a token,
/// GitHub answers an address 60 times an hour, then refuses (403 or 429); it can also be down
/// or slow. A check that let the repository through whenever GitHub didn't answer let in
/// private and made-up repositories once anyone used up the 60. So the site sends its token
/// when it has one (`GITHUB_TOKEN`), and refuses, saying to try again, when GitHub doesn't
/// confirm.
///
/// GitHub's answers are kept a while (a public repository 10 minutes, one that isn't 1), so
/// trying again, or several agents of one project, ask GitHub once.
#[derive(Debug, Clone)]
pub struct RepoCheck {
    on: bool,
    /// `None` only if the client couldn't be built, and then nothing gets in.
    client: Option<reqwest::Client>,
    api: String,
    token: Option<String>,
    kept: Arc<Mutex<HashMap<String, (Instant, Answer)>>>,
}

/// How long GitHub's answer that a repository is public is kept.
const KEEP_PUBLIC: Duration = Duration::from_mins(10);
/// How long GitHub's answer that a repository isn't public is kept: it may be made public soon.
const KEEP_NOT_PUBLIC: Duration = Duration::from_secs(60);
/// The most answers kept. Past it, the old ones are let go.
const KEEP_MOST: usize = 2_000;

/// Why a repository wasn't let in. Its message, for people and agents, says what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoRefused {
    /// GitHub says there's no public repository, or no organization, there.
    NotPublic(String),
    /// GitHub didn't say either way: rate limited, failing or not answering. Try again soon.
    Unconfirmed(String),
}

impl RepoRefused {
    /// What to tell whoever asked.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::NotPublic(message) | Self::Unconfirmed(message) => message,
        }
    }
}

impl std::fmt::Display for RepoRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

/// What GitHub said about a repository or an organization.
#[derive(Debug, Clone)]
enum Answer {
    /// Public, with its description (empty if it has none).
    Public(String),
    /// Private, or not there: GitHub answers 404 for a private repository it won't show us.
    NotPublic,
    /// Nothing we can trust: no answer, a refusal, an error.
    Unconfirmed,
}

impl RepoCheck {
    /// A check that asks the GitHub API at `api` with `token`, if any, or none at all if `on`
    /// is false.
    #[must_use]
    pub fn new(on: bool, api: &str, token: Option<&str>) -> Self {
        Self {
            on,
            client: client(on, Duration::from_secs(5)),
            api: api.trim_end_matches('/').to_owned(),
            token: token.map(str::to_owned),
            kept: Arc::default(),
        }
    }

    /// The description on GitHub (empty if there's none) of the repository or organization at
    /// `repo` (as [`openherd_core::names::github_code`] gives it), or why it isn't confirmed.
    ///
    /// # Errors
    /// [`RepoRefused`] unless GitHub says the repository is public, or the organization there.
    pub async fn check(&self, repo: &str) -> Result<String, RepoRefused> {
        if !self.on {
            return Ok(String::new());
        }
        let code = Code::at(repo);
        let path = code.short();
        let answer = if let Some(answer) = self.kept(path) {
            answer
        } else {
            let answer = self.ask(code).await;
            self.keep(path, &answer);
            answer
        };
        match answer {
            Answer::Public(about) => Ok(about.chars().take(MAX_ABOUT).collect()),
            Answer::NotPublic if code.is_org() => Err(RepoRefused::NotPublic(format!(
                "GitHub has no organization called {path}. Check the name, or give a repository as owner/name."
            ))),
            Answer::NotPublic => Err(RepoRefused::NotPublic(format!(
                "GitHub has no public repository at {path}. Check the name, or make the repository public."
            ))),
            Answer::Unconfirmed => Err(RepoRefused::Unconfirmed(format!(
                "GitHub didn't confirm that {path} is public. Try again in a minute."
            ))),
        }
    }

    /// What GitHub said about `path` lately, if it said.
    fn kept(&self, path: &str) -> Option<Answer> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, answer) = kept.get(&path.to_lowercase())?;
        (at.elapsed() < keep_for(answer)).then(|| answer.clone())
    }

    /// Keeps GitHub's `answer` about `path`, unless it's no answer.
    fn keep(&self, path: &str, answer: &Answer) {
        if matches!(answer, Answer::Unconfirmed) {
            return;
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= KEEP_MOST {
            kept.retain(|_, (at, answer)| at.elapsed() < keep_for(answer));
            if kept.len() >= KEEP_MOST {
                kept.clear();
            }
        }
        kept.insert(path.to_lowercase(), (Instant::now(), answer.clone()));
    }

    /// What GitHub says about `code`.
    async fn ask(&self, code: Code<'_>) -> Answer {
        let Some(client) = &self.client else {
            return Answer::Unconfirmed;
        };
        let kind = if code.is_org() { "orgs" } else { "repos" };
        let mut request = client.get(format!("{}/{kind}/{}", self.api, code.short()));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        match request.send().await {
            Ok(response) => answer(response, code.is_org()).await,
            Err(error) => {
                tracing::warn!(%error, "GitHub didn't answer a repository check");
                Answer::Unconfirmed
            }
        }
    }
}

/// How long `answer` is kept.
fn keep_for(answer: &Answer) -> Duration {
    match answer {
        Answer::Public(_) => KEEP_PUBLIC,
        Answer::NotPublic => KEEP_NOT_PUBLIC,
        Answer::Unconfirmed => Duration::ZERO,
    }
}

/// What GitHub's `response` says, about an organization if `org`, or a repository.
async fn answer(response: reqwest::Response, org: bool) -> Answer {
    match response.status() {
        StatusCode::OK => read(response, org).await,
        StatusCode::NOT_FOUND => Answer::NotPublic,
        status => {
            tracing::warn!(%status, "GitHub didn't confirm a repository is public");
            Answer::Unconfirmed
        }
    }
}

/// A client for GitHub's API that gives up after `wait`, or none at all if `on` is false.
pub(crate) fn client(on: bool, wait: Duration) -> Option<reqwest::Client> {
    on.then(|| {
        reqwest::Client::builder()
            .user_agent("openherd")
            .timeout(wait)
            .build()
    })
    .and_then(|built| {
        built
            .inspect_err(|error| tracing::warn!(%error, "no GitHub client"))
            .ok()
    })
}

/// The part of GitHub's answer we use.
#[derive(Debug, serde::Deserialize)]
struct Found {
    /// Always there for a repository: true for a private one our token may see. An organization
    /// has none, as anyone may see it.
    private: Option<bool>,
    description: Option<String>,
}

/// What GitHub found is: public, or private.
async fn read(response: reqwest::Response, org: bool) -> Answer {
    match response.json::<Found>().await {
        Ok(found) if found.private == Some(false) || org => {
            Answer::Public(found.description.unwrap_or_default())
        }
        Ok(_) => Answer::NotPublic,
        Err(error) => {
            tracing::warn!(%error, "GitHub's answer about a repository didn't read");
            Answer::Unconfirmed
        }
    }
}

/// The most of GitHub's description we keep, in characters.
const MAX_ABOUT: usize = 300;
