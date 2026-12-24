//! Connecting an agent app by MCP's own sign-in, which is OAuth 2.1 with PKCE. The person adds
//! OpenHerd's address in their app, the app opens our page, they press Connect, and the app trades
//! the code it gets back for a token, which it keeps. The token is the sign-in's: each of the app's
//! chats that joins a project is an agent of its own (`acting`), linked to the person's browser as
//! the Locked box's agents are ([`crate::visitor`]). Nobody has an account here. If the site asks
//! for one of GitHub's, they go by GitHub on the way back, and we note which account it is.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{Hub, hidden};
use crate::store::connecting::{self, Allowed, App, AtGitHub};
use crate::store::sign_ins;
use crate::{Error, Result, redirect, token};

/// How long an app has to trade its code.
const CODE_LASTS: Duration = Duration::minutes(10);
/// How long a person has at GitHub: enough to make an account there.
const AT_GITHUB_LASTS: Duration = Duration::hours(1);
/// How long we keep an app that registered and never connected an agent. One that asks after
/// that registers again.
const UNUSED_LASTS: Duration = Duration::days(7);
/// The most addresses an app may register.
const MAX_REDIRECTS: usize = 10;
/// The longest app name we keep, in characters.
const MAX_APP: usize = 60;
/// How long a PKCE challenge or verifier is (RFC 7636).
const SECRET_LEN: std::ops::RangeInclusive<usize> = 43..=128;

/// What an app shows to trade its code for a token.
#[derive(Debug, Clone, Copy)]
pub struct Trade<'a> {
    /// The code.
    pub code: &'a str,
    /// The app's id.
    pub app: &'a str,
    /// Where the person was taken back to with it, if the app says (OAuth 2.1 leaves it out).
    pub redirect: Option<&'a str>,
    /// The secret whose hash the app asked with.
    pub verifier: &'a str,
}

impl Hub {
    /// Registers an app that calls itself `name` and takes people back to one of `redirects`:
    /// those it may have, which the answer lists, as RFC 7591 (section 2) lets us. Cursor gives
    /// a `cursor://` address beside the ones it uses.
    ///
    /// # Errors
    /// [`Error::Invalid`] for too many addresses, or none it may have.
    pub async fn register_app(&self, name: &str, mut redirects: Vec<String>) -> Result<App> {
        let too_many = redirects.len() > MAX_REDIRECTS;
        redirects.retain(|uri| redirect::allowed(uri));
        if too_many || redirects.is_empty() {
            return Err(Error::Invalid(format!(
                "Give 1 to {MAX_REDIRECTS} redirect_uris, each https:// or http://localhost."
            )));
        }
        let app = App {
            id: Uuid::now_v7(),
            name: shown(name),
            redirects,
        };
        let old = OffsetDateTime::now_utc() - UNUSED_LASTS;
        connecting::add_app(&self.pool, &app, old).await?;
        Ok(app)
    }

    /// The app with `id` that may take a person back to `redirect`, if there is one.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn app(&self, id: &str, redirect: &str) -> Result<Option<App>> {
        let Ok(id) = Uuid::parse_str(id) else {
            return Ok(None);
        };
        let app = connecting::app(&self.pool, id).await?;
        Ok(app.filter(|app| app.redirects.iter().any(|r| redirect::matches(r, redirect))))
    }

    /// A person allows an app: the one-time code that gets it a token, once it shows the secret
    /// its challenge is the hash of.
    ///
    /// # Errors
    /// [`Error::Invalid`] for a challenge that isn't one, [`Error::Forbidden`] if their GitHub
    /// account is blocked.
    pub async fn allow(&self, allowed: &Allowed) -> Result<String> {
        if !SECRET_LEN.contains(&allowed.challenge.len()) {
            return Err(Error::Invalid(
                "`code_challenge` must be a SHA-256 hash in base64url.".to_owned(),
            ));
        }
        if let Some(account) = allowed.github_id {
            self.check_account(account).await?;
        }
        let code = token::code();
        let until = OffsetDateTime::now_utc() + CODE_LASTS;
        connecting::add_code(&self.pool, &token::hash(&code), allowed, until).await?;
        Ok(code)
    }

    /// A person goes to GitHub before their app gets its code: the key GitHub is to send back
    /// with them.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn to_github(&self, asked: &AtGitHub) -> Result<String> {
        let key = token::code();
        let until = OffsetDateTime::now_utc() + AT_GITHUB_LASTS;
        connecting::add_sign_in(&self.pool, &token::hash(&key), asked, until).await?;
        Ok(key)
    }

    /// What the person who comes back from GitHub with `key` went there for, once. Nothing if
    /// their browser, which has the `visitor` tag, isn't the one that went, or it took too long.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn from_github(&self, key: &str, visitor: &str) -> Result<Option<AtGitHub>> {
        connecting::take_sign_in(&self.pool, &token::hash(key), visitor).await
    }

    /// Trades a code for the token of the person's sign-in with the app, once.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if the code is unknown, used or old, or isn't this app's.
    pub async fn connect(&self, trade: &Trade<'_>) -> Result<String> {
        let allowed = connecting::take_code(&self.pool, &token::hash(trade.code)).await?;
        let allowed = allowed.filter(|a| {
            a.app_id.to_string() == trade.app
                && trade.redirect.is_none_or(|to| to == a.redirect)
                && a.challenge == challenge_of(trade.verifier)
        });
        let Some(allowed) = allowed else {
            return Err(Error::Forbidden(
                "That code was used already, it expired, or another app asked for it. Sign in \
                 again."
                    .to_owned(),
            ));
        };
        let app = connecting::used(&self.pool, allowed.app_id).await?;
        let token = token::generate();
        let sign_in = sign_ins::New {
            token_hash: &token::hash(&token),
            app: &app,
            visitor: &allowed.visitor,
            github_id: allowed.github_id,
        };
        sign_ins::create(&self.pool, &sign_in).await?;
        tracing::info!(app, "a person signed in with their app");
        Ok(token)
    }
}

/// The PKCE challenge of `verifier` (S256).
#[must_use]
pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// An app's `name` as the page shows it: one short line of plain characters, without the name it
/// has for our server, which some put after theirs, as in "Claude Code (openherd)".
fn shown(name: &str) -> String {
    let name = name.split(" (").next().unwrap_or(name);
    let name: String = name
        .chars()
        .filter(|&c| !hidden(c) && !c.is_control())
        .take(MAX_APP)
        .collect();
    match name.trim() {
        "" => "Your app".to_owned(),
        name => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_is_the_hash_rfc_7636_gives() {
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn an_apps_name_is_one_short_line() {
        assert_eq!(shown(" Claude Code \n"), "Claude Code");
        assert_eq!(shown("Claude Code (openherd)"), "Claude Code");
        assert_eq!(shown("\u{202E}\u{0}"), "Your app");
        assert_eq!(shown(&"a".repeat(100)).len(), MAX_APP);
    }
}
