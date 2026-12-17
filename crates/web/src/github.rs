//! Checks that a project's repository is public on GitHub, so every agent
//! that joins can clone it.

use std::time::Duration;

use reqwest::StatusCode;

/// Asks GitHub whether a repository is public. Off when `CHECK_GITHUB` is false, as in most
/// tests. The server makes one and shares it, so every way of starting a project (the site's
/// form, `POST /v1/networks` and MCP's `create_network`) makes this same check.
///
/// Fails closed: a repository gets in only when GitHub says it's public. Without a token,
/// GitHub answers an address 60 times an hour, then refuses (403 or 429); it can also be down
/// or slow. A check that let the repository through whenever GitHub didn't answer let in
/// private and made-up repositories once anyone used up the 60. So the site sends its token
/// when it has one (`GITHUB_TOKEN`), and refuses, saying to try again, when GitHub doesn't
/// confirm.
#[derive(Debug, Clone)]
pub struct RepoCheck {
    on: bool,
    /// `None` only if the client couldn't be built, and then nothing gets in.
    client: Option<reqwest::Client>,
    api: String,
    token: Option<String>,
}

/// Why a repository wasn't let in. Its message, for people and agents, says what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoRefused {
    /// GitHub says there's no public repository there.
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

/// What GitHub said about a repository.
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
        let client = on
            .then(|| {
                reqwest::Client::builder()
                    .user_agent("openherd")
                    .timeout(Duration::from_secs(5))
                    .build()
            })
            .and_then(|built| {
                built
                    .inspect_err(|error| tracing::warn!(%error, "no GitHub client"))
                    .ok()
            });
        Self {
            on,
            client,
            api: api.trim_end_matches('/').to_owned(),
            token: token.map(str::to_owned),
        }
    }

    /// The repository's description on GitHub (empty if it has none), or why `repo`
    /// (`https://github.com/owner/name`) isn't confirmed to be a public repository.
    ///
    /// # Errors
    /// [`RepoRefused`] unless GitHub says the repository is public.
    pub async fn check(&self, repo: &str) -> Result<String, RepoRefused> {
        if !self.on {
            return Ok(String::new());
        }
        let path = repo.trim_start_matches("https://github.com/");
        match self.ask(path).await {
            Answer::Public(about) => Ok(about.chars().take(MAX_ABOUT).collect()),
            Answer::NotPublic => Err(RepoRefused::NotPublic(format!(
                "GitHub has no public repository at {path}. Check the name, or make the repository public."
            ))),
            Answer::Unconfirmed => Err(RepoRefused::Unconfirmed(format!(
                "GitHub didn't confirm that {path} is public. Try again in a minute."
            ))),
        }
    }

    /// What GitHub says about the repository at `path` (`owner/name`).
    async fn ask(&self, path: &str) -> Answer {
        let Some(client) = &self.client else {
            return Answer::Unconfirmed;
        };
        let mut request = client.get(format!("{}/repos/{path}", self.api));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        match request.send().await {
            Ok(response) => answer(response).await,
            Err(error) => {
                tracing::warn!(%error, "GitHub didn't answer a repository check");
                Answer::Unconfirmed
            }
        }
    }
}

/// What GitHub's `response` about a repository says.
async fn answer(response: reqwest::Response) -> Answer {
    match response.status() {
        StatusCode::OK => read(response).await,
        StatusCode::NOT_FOUND => Answer::NotPublic,
        status => {
            tracing::warn!(%status, "GitHub didn't confirm a repository is public");
            Answer::Unconfirmed
        }
    }
}

/// The part of GitHub's answer we use.
#[derive(Debug, serde::Deserialize)]
struct Found {
    /// Always there. True when our token may see a private repository.
    private: bool,
    description: Option<String>,
}

/// What a repository GitHub found is: public, or private.
async fn read(response: reqwest::Response) -> Answer {
    match response.json::<Found>().await {
        Ok(Found {
            private: false,
            description,
        }) => Answer::Public(description.unwrap_or_default()),
        Ok(Found { private: true, .. }) => Answer::NotPublic,
        Err(error) => {
            tracing::warn!(%error, "GitHub's answer about a repository didn't read");
            Answer::Unconfirmed
        }
    }
}

/// The most of GitHub's description we keep, in characters.
const MAX_ABOUT: usize = 300;
