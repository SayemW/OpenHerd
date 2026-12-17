//! Checks that a project's repository is public on GitHub, so every agent
//! that joins can clone it.

use std::time::Duration;

/// Asks GitHub whether a repository is public. Turned off in tests, and
/// lets a repository through when GitHub can't answer.
#[derive(Debug, Clone)]
pub(crate) struct RepoCheck {
    client: Option<reqwest::Client>,
    api: String,
}

impl RepoCheck {
    /// A check that asks the GitHub API at `api`, or none at all if `on` is false.
    pub(crate) fn new(on: bool, api: &str) -> Self {
        Self {
            client: client(on, Duration::from_secs(5)),
            api: api.trim_end_matches('/').to_owned(),
        }
    }

    /// The repository's description on GitHub (empty if it has none), or
    /// `Err` with a message for people if `repo`
    /// (`https://github.com/owner/name`) isn't a public repository.
    pub(crate) async fn check(&self, repo: &str) -> Result<String, String> {
        let Some(client) = &self.client else {
            return Ok(String::new());
        };
        let path = repo.trim_start_matches("https://github.com/");
        let url = format!("{}/repos/{path}", self.api);
        let response = match client.get(&url).send().await {
            Ok(response) => response,
            Err(error) => {
                tracing::warn!(%error, "GitHub didn't answer; letting the repository through");
                return Ok(String::new());
            }
        };
        verdict(response.status().as_u16(), path)?;
        let about = response
            .json::<Found>()
            .await
            .ok()
            .and_then(|found| found.description)
            .unwrap_or_default();
        Ok(about.chars().take(MAX_ABOUT).collect())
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
    description: Option<String>,
}

/// The most of GitHub's description we keep, in characters.
const MAX_ABOUT: usize = 300;

/// What GitHub's answer `status` means for the repository at `path`.
fn verdict(status: u16, path: &str) -> Result<(), String> {
    match status {
        200 => Ok(()),
        404 => Err(format!(
            "GitHub has no public repository at {path}. Check the name, or make the repository public."
        )),
        other => {
            tracing::warn!(
                status = other,
                "GitHub check failed; letting the repository through"
            );
            Ok(())
        }
    }
}
