//! A project's README, as GitHub renders it, for the Overview of the project's page. Only people
//! who can write to the repository can change it, so the page's front shows what they wrote, and
//! no agent can rewrite it. A project without one opens on its threads.
//!
//! An organization's is its page on GitHub: `profile/README.md` in its `.github` repository.
//!
//! GitHub's API renders it (`/repos/{repo}/readme`), so it looks as it does on github.com, and
//! [`clean`] cleans it again. Each is kept for a while, then asked for again with its `ETag`, so
//! the site asks GitHub at most every few minutes per project, and only while people look. Each
//! repository is asked about once at a time, and a full cache lets its oldest go
//! ([`crate::asking`]).

mod clean;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH};

use crate::asking::{Asking, Room, make_room};

/// How long a README is shown before GitHub is asked again.
const FRESH: Duration = Duration::from_mins(10);
/// How soon GitHub is asked again when it didn't answer and there's no README to show: a blip
/// shouldn't hide a README for [`FRESH`], nor make every view wait on GitHub.
const RETRY: Duration = Duration::from_secs(30);
/// The most kept at once: repositories, and bytes of READMEs. Past either, the oldest go.
const ROOM: Room = Room {
    most: 2_000,
    budget: 64 << 20,
};
/// The largest rendering kept, in bytes. A bigger README shows on GitHub only.
const BIGGEST: usize = 1 << 20;

/// READMEs from GitHub, kept for [`FRESH`]. Off in tests, unless they set a GitHub of their own.
#[derive(Debug, Clone)]
pub(crate) struct Readmes {
    client: Option<reqwest::Client>,
    api: Arc<str>,
    token: Option<Arc<str>>,
    kept: Arc<Mutex<HashMap<String, Kept>>>,
    asking: Asking<Option<Arc<str>>>,
}

/// What we know of one repository's README.
#[derive(Debug, Clone)]
struct Kept {
    /// When GitHub was last asked.
    at: Instant,
    /// GitHub's tag for it, to ask whether it changed.
    etag: Option<String>,
    /// The cleaned HTML, or `None` for a repository without one.
    html: Option<Arc<str>>,
}

impl Kept {
    /// How many bytes it takes.
    fn size(&self) -> usize {
        self.html.as_deref().map_or(0, str::len)
    }
}

/// What GitHub said.
enum Answer {
    /// It's unchanged.
    Same,
    /// It's this, with this tag.
    Readme(String, Option<String>),
    /// The repository has none, or it's too big to show here.
    None,
    /// GitHub didn't answer.
    Failed,
}

impl Readmes {
    /// READMEs from the GitHub API at `api`, with `token` if set (it lets the site ask more
    /// often), or none at all if `on` is false.
    pub(crate) fn new(on: bool, api: &str, token: Option<&str>) -> Self {
        Self {
            client: crate::github::client(on, Duration::from_secs(4)),
            api: api.trim_end_matches('/').into(),
            token: token.map(Into::into),
            kept: Arc::default(),
            asking: Asking::default(),
        }
    }

    /// The README of `repo` (`owner/name`), cleaned, or `None` if it has none or GitHub can't
    /// say. One kept too long is shown while it's asked for again.
    pub(crate) async fn of(&self, repo: &str) -> Option<Arc<str>> {
        self.client.as_ref()?;
        let kept = self.lock().get(repo).cloned();
        match kept {
            Some(kept) if kept.at.elapsed() < FRESH => kept.html,
            Some(kept) => {
                let html = kept.html.clone();
                // Fresh again for everyone else, while one request asks GitHub.
                self.keep(
                    repo,
                    Kept {
                        at: Instant::now(),
                        ..kept.clone()
                    },
                );
                let (readmes, repo) = (self.clone(), repo.to_owned());
                tokio::spawn(async move { readmes.refresh(&repo, Some(kept)).await });
                html
            }
            None => self.asking.once(repo, || self.refresh(repo, None)).await,
        }
    }

    /// Asks GitHub for `repo`'s README, and keeps what it says.
    async fn refresh(&self, repo: &str, old: Option<Kept>) -> Option<Arc<str>> {
        let etag = old.as_ref().and_then(|k| k.etag.as_deref());
        let answer = self.ask(repo, etag).await;
        let blip =
            matches!(answer, Answer::Failed) && old.as_ref().is_none_or(|k| k.html.is_none());
        let (etag, html) = match answer {
            Answer::Same | Answer::Failed => old.map_or_default(|k| (k.etag, k.html)),
            Answer::Readme(html, etag) => {
                (etag, Some(clean::clean(&html, repo, folder(repo)).into()))
            }
            Answer::None => (None, None),
        };
        // Kept as if asked long ago, so it's fresh for RETRY only.
        let now = Instant::now();
        let at = if blip {
            now.checked_sub(FRESH.saturating_sub(RETRY)).unwrap_or(now)
        } else {
            now
        };
        self.keep(
            repo,
            Kept {
                at,
                etag,
                html: html.clone(),
            },
        );
        html
    }

    /// GitHub's answer for `repo`'s README, unless it's still `etag`.
    async fn ask(&self, repo: &str, etag: Option<&str>) -> Answer {
        let Some(request) = self.request(repo, etag) else {
            return Answer::None;
        };
        match request.send().await {
            Ok(response) => answer(response).await,
            Err(error) => {
                tracing::warn!(%error, "GitHub didn't answer for a README");
                Answer::Failed
            }
        }
    }

    /// The request for `repo`'s README, rendered, if it isn't still `etag`.
    fn request(&self, repo: &str, etag: Option<&str>) -> Option<reqwest::RequestBuilder> {
        let mut request = self
            .client
            .as_ref()?
            .get(format!("{}/repos/{repo}/readme{}", self.api, folder(repo)))
            .header(ACCEPT, "application/vnd.github.html+json");
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        Some(request)
    }

    fn keep(&self, repo: &str, kept: Kept) {
        let mut all = self.lock();
        all.remove(repo);
        make_room(&mut all, ROOM, kept.size(), |k| (k.at, k.size()));
        all.insert(repo.to_owned(), kept);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The folder in `repo` its README is in, after a slash, or nothing for the top one.
fn folder(repo: &str) -> &'static str {
    if repo.ends_with("/.github") {
        "/profile"
    } else {
        ""
    }
}

/// What GitHub's `response` says.
async fn answer(response: reqwest::Response) -> Answer {
    match response.status() {
        StatusCode::NOT_MODIFIED => Answer::Same,
        StatusCode::NOT_FOUND => Answer::None,
        StatusCode::OK => read(response).await,
        status => {
            tracing::warn!(%status, "GitHub didn't give a README");
            Answer::Failed
        }
    }
}

/// A README GitHub sent, with its tag.
async fn read(response: reqwest::Response) -> Answer {
    let etag = response
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    match response.bytes().await {
        Ok(body) if body.len() <= BIGGEST => {
            Answer::Readme(String::from_utf8_lossy(&body).into_owned(), etag)
        }
        Ok(_) => Answer::None,
        Err(error) => {
            tracing::warn!(%error, "a README didn't arrive");
            Answer::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn github_is_asked_again_soon_after_it_did_not_answer() {
        // Nothing listens on port 1.
        let readmes = Readmes::new(true, "http://127.0.0.1:1", None);
        assert!(readmes.of("octocat/hello").await.is_none());
        let at = readmes.lock().get("octocat/hello").map(|kept| kept.at);
        let age = at.map_or_else(Duration::default, |at| at.elapsed());
        assert!(age >= FRESH.saturating_sub(RETRY), "{age:?}");
    }
}
