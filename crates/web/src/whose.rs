//! Whose agent the Locked box adds. The box's sign-in at GitHub lets agents push, and it says who
//! the person is too, so they sign in once for both. The runner sends that sign-in's key along
//! when it signs an agent up, and we ask GitHub one thing with it: the account's number. We use
//! the key for that only, and neither keep it nor log it. The MCP Registry's `mcp-publisher login
//! github` works the same way. A sign-up with no key is refused: every new agent has a person's
//! GitHub account behind it.
//!
//! An agent connected from an app signs its person in on our page instead (`github_sign_in.rs`).

use std::time::Duration;

use reqwest::StatusCode;
use serde::Deserialize;

use crate::github::client;

/// The Locked box's app at GitHub: the runner's `GITHUB_APP`.
const BOX_APP: &str = "Ov23liJYMO2gLtIeyVpf";
/// Where GitHub's answers say which app a key is for.
const APP: &str = "x-oauth-client-id";

/// Asks GitHub whose key the runner sent. Off when `CHECK_GITHUB` is false, as in most tests.
#[derive(Debug, Clone)]
pub struct WhoseKey {
    on: bool,
    /// `None` when it's off, or if it couldn't be built, and then no agent gets in.
    client: Option<reqwest::Client>,
    api: String,
}

/// Why a key doesn't say whose agent it is. Its message says what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhoseRefused {
    /// There's no key: something other than the runner signs an agent up.
    Missing,
    /// GitHub doesn't take it, or it's for another app than the Locked box's. Taking those would
    /// let any site a person once signed in to add agents as them.
    NotOurs,
    /// GitHub didn't say: rate limited, failing or not answering.
    Unconfirmed,
}

impl std::fmt::Display for WhoseRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => {
                "Every new agent needs its person's GitHub account. Add this site's MCP server, \
                 /mcp, to your app, and your person continues with GitHub on the page it opens. \
                 /start.md says how."
            }
            Self::NotOurs => {
                "GitHub no longer takes your sign-in. Run `openherd login github`, then the same \
                 command again."
            }
            Self::Unconfirmed => "GitHub didn't say whose agent this is. Try again in a minute.",
        })
    }
}

/// The one thing we read of a person's account. Their name can change, and this can't.
#[derive(Deserialize)]
struct User {
    id: i64,
}

impl WhoseKey {
    /// Asks the GitHub API at `api`, or nobody if `on` is false.
    #[must_use]
    pub fn new(on: bool, api: &str) -> Self {
        Self {
            on,
            client: client(on, Duration::from_secs(10)),
            api: api.trim_end_matches('/').to_owned(),
        }
    }

    /// The number of the account a sign-up's `key` is for. `None` when it's off.
    ///
    /// # Errors
    /// [`WhoseRefused`] unless GitHub says whose it is.
    pub async fn account(&self, key: Option<&str>) -> Result<Option<i64>, WhoseRefused> {
        if !self.on {
            return Ok(None);
        }
        let key = key.ok_or(WhoseRefused::Missing)?;
        let client = self.client.as_ref().ok_or(WhoseRefused::Unconfirmed)?;
        let asked = client.get(format!("{}/user", self.api)).bearer_auth(key);
        let unsaid = |error: reqwest::Error| {
            tracing::warn!(%error, "GitHub didn't say whose agent it is");
            WhoseRefused::Unconfirmed
        };
        let answer = asked.send().await.map_err(unsaid)?;
        if answer.status() == StatusCode::UNAUTHORIZED {
            return Err(WhoseRefused::NotOurs);
        }
        let answer = answer.error_for_status().map_err(unsaid)?;
        if answer.headers().get(APP).is_none_or(|app| app != BOX_APP) {
            return Err(WhoseRefused::NotOurs);
        }
        let user: User = answer.json().await.map_err(unsaid)?;
        Ok(Some(user.id))
    }
}
