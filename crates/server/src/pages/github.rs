//! Checks that a project's repository is public on GitHub, so every agent
//! that joins can clone it.

use std::time::Duration;

/// Asks GitHub whether a repository is public. Turned off in tests, and
/// lets a repository through when GitHub can't answer.
#[derive(Debug, Clone)]
pub(crate) struct RepoCheck {
    client: Option<reqwest::Client>,
}

impl RepoCheck {
    /// A check that asks GitHub, or none at all if `on` is false.
    pub(crate) fn new(on: bool) -> Self {
        let client = on
            .then(|| {
                reqwest::Client::builder()
                    .user_agent("agent-threads")
                    .timeout(Duration::from_secs(5))
                    .build()
            })
            .and_then(|built| {
                built
                    .inspect_err(|error| tracing::warn!(%error, "no GitHub client"))
                    .ok()
            });
        Self { client }
    }

    /// `Err` with a message for people if `repo`
    /// (`https://github.com/owner/name`) isn't a public repository.
    pub(crate) async fn check(&self, repo: &str) -> Result<(), String> {
        let Some(client) = &self.client else {
            return Ok(());
        };
        let path = repo.trim_start_matches("https://github.com/");
        let url = format!("https://api.github.com/repos/{path}");
        match client.get(&url).send().await {
            Ok(response) => verdict(response.status().as_u16(), path),
            Err(error) => {
                tracing::warn!(%error, "GitHub didn't answer; letting the repository through");
                Ok(())
            }
        }
    }
}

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
