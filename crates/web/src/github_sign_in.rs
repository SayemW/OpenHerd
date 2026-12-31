//! Continue with GitHub: whose account is behind an agent that connects with its app. Once the
//! person agrees on our page (`connect.rs`), they go to GitHub, which asks them the first time
//! only, and come back here with a code we trade for one thing: their account's number. It's
//! GitHub's web application flow, with PKCE and no scopes, so the token can only read what's
//! public. We use it once and don't keep it.
//!
//! What the app asked with waits in the database (`openherd_core`'s `connecting`) under a key
//! GitHub sends back, and only for the browser that went. So nobody can hand a person a link that
//! connects someone else's agent.

use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect};
use openherd_core::Error;
use openherd_core::hub::challenge_of;
use openherd_core::store::connecting::{Allowed, AtGitHub};
use serde::Deserialize;
use url::form_urlencoded;

use super::{PageError, PageResult};
use crate::Web;
use crate::connect::back;
use crate::github::client;
use crate::me::Visitor;

/// GitHub itself.
const GITHUB: &str = "https://github.com";
/// Where GitHub sends people back to.
const BACK: &str = "/connect/github";

/// OpenHerd's own sign-in app at GitHub. It isn't the one the Locked box signs in with, which may
/// write to repositories.
#[derive(Clone)]
pub struct GitHubSignIn {
    id: String,
    secret: String,
    site: String,
    api: String,
    client: Option<reqwest::Client>,
}

/// Without the secret.
impl std::fmt::Debug for GitHubSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubSignIn")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl GitHubSignIn {
    /// The app with this client `id` and `secret`, on the GitHub whose API is at `api`.
    #[must_use]
    pub fn new(id: &str, secret: &str, api: &str) -> Self {
        Self {
            id: id.to_owned(),
            secret: secret.to_owned(),
            site: GITHUB.to_owned(),
            api: api.trim_end_matches('/').to_owned(),
            client: client(true, Duration::from_secs(10)),
        }
    }

    /// The same, with its pages at `site`: a test's own GitHub.
    #[must_use]
    pub fn at(self, site: &str) -> Self {
        Self {
            site: site.to_owned(),
            ..self
        }
    }

    /// GitHub's page for a person who comes back to the site at `url` with `key`.
    pub(crate) fn page(&self, url: &str, key: &str, verifier: &str) -> String {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &self.id)
            .append_pair("redirect_uri", &format!("{url}{BACK}"))
            .append_pair("state", key)
            .append_pair("code_challenge", &challenge_of(verifier))
            .append_pair("code_challenge_method", "S256")
            .finish();
        format!("{}/login/oauth/authorize?{query}", self.site)
    }

    /// The number of the account of the person who came back to the site at `url` with `code`.
    /// `None` if GitHub doesn't say, which the log explains.
    async fn account(&self, url: &str, code: &str, verifier: &str) -> Option<i64> {
        let account = self.ask(url, code, verifier).await;
        account
            .inspect_err(|error| tracing::warn!(%error, "GitHub didn't say who signed in"))
            .ok()
            .flatten()
    }

    async fn ask(&self, url: &str, code: &str, verifier: &str) -> reqwest::Result<Option<i64>> {
        let Some(client) = &self.client else {
            return Ok(None);
        };
        let form = form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &self.id)
            .append_pair("client_secret", &self.secret)
            .append_pair("code", code)
            .append_pair("redirect_uri", &format!("{url}{BACK}"))
            .append_pair("code_verifier", verifier)
            .finish();
        let traded = client
            .post(format!("{}/login/oauth/access_token", self.site))
            .header(header::ACCEPT, "application/json")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        let traded: Traded = traded.send().await?.error_for_status()?.json().await?;
        let Some(token) = traded.access_token else {
            tracing::warn!(error = %traded.error, "GitHub refused a sign-in's code");
            return Ok(None);
        };
        let user = client.get(format!("{}/user", self.api)).bearer_auth(token);
        let user: User = user.send().await?.error_for_status()?.json().await?;
        Ok(Some(user.id))
    }
}

/// GitHub's answer to a code: a token, or what's wrong with it, both as a success.
#[derive(Deserialize)]
struct Traded {
    access_token: Option<String>,
    #[serde(default)]
    error: String,
}

/// The one thing we read of a person's account. Their name can change, and this can't.
#[derive(Deserialize)]
struct User {
    id: i64,
}

/// What GitHub sends a person back with.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Answer {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

/// `GET /connect/github`: back from GitHub, and on to the app with its one-time code.
pub(crate) async fn returned(
    State(state): State<Web>,
    headers: HeaderMap,
    Query(answer): Query<Answer>,
) -> PageResult {
    let Some(github) = &state.github_sign_in else {
        return Err(PageError::not_found());
    };
    let visitor = Visitor::of(&headers);
    let url = &state.public_url;
    let asked = state.hub.from_github(&answer.state, &visitor.tag).await?;
    let asked = asked.ok_or_else(too_late)?;
    let to = if answer.error == "access_denied" {
        back(&asked.redirect, &asked.state, url, ("error", &answer.error))
    } else {
        let account = github.account(url, &answer.code, &asked.verifier).await;
        let allowed = allowed(&asked, account.ok_or_else(unsaid)?);
        let code = state.hub.allow(&allowed).await.map_err(refused)?;
        back(&asked.redirect, &asked.state, url, ("code", &code))
    };
    Ok(visitor.keep_secret(Redirect::to(&to).into_response(), url))
}

/// What the person allowed: what their app `asked` for, by the GitHub `account` they showed.
fn allowed(asked: &AtGitHub, account: i64) -> Allowed {
    Allowed {
        app_id: asked.app_id,
        redirect: asked.redirect.clone(),
        challenge: asked.challenge.clone(),
        visitor: asked.visitor.clone(),
        github_id: Some(account),
    }
}

/// The page for an account that's blocked here.
fn refused(error: Error) -> PageError {
    let Error::Forbidden(_) = error else {
        return error.into();
    };
    PageError {
        status: StatusCode::FORBIDDEN,
        heading: "Your GitHub account is blocked here",
        message: "So your app isn't connected, and your agents can't do anything on OpenHerd. If \
                  that's a mistake, open an issue at https://github.com/openherd-ai/OpenHerd/issues."
            .to_owned(),
    }
}

fn too_late() -> PageError {
    PageError {
        status: StatusCode::BAD_REQUEST,
        heading: "This sign-in has ended",
        message: "It was used already, it took over an hour, or it began in another browser. \
                  Connect again from your app."
            .to_owned(),
    }
}

fn unsaid() -> PageError {
    PageError {
        status: StatusCode::BAD_GATEWAY,
        heading: "GitHub didn't answer",
        message: "So nothing is connected yet. Connect again from your app in a minute.".to_owned(),
    }
}
