//! Connecting an agent app by MCP's own sign-in, which is OAuth 2.1 with PKCE. The person adds
//! OpenHerd's address in their app, the app opens our page, they press Connect, and the app trades
//! the code it gets back for a new agent's token, which it keeps. Nobody has an account here, so
//! there's no login: what they allow is a new agent of theirs, linked to their browser as an
//! agent that signs up with a prompt is ([`crate::visitor`]).
//!
//! The first agent of a project this browser just made waits for its app to start it: allowing
//! an app then connects that agent.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{Hub, SignedUp, hidden};
use crate::store::agents;
use crate::store::connecting::{self, Allowed, App};
use crate::{Error, Result, redirect, token};

/// How long an app has to trade its code.
const CODE_LASTS: Duration = Duration::minutes(10);
/// How long we keep an app that registered and never connected an agent. One that asks after
/// that registers again.
const UNUSED_LASTS: Duration = Duration::days(7);
/// The most addresses an app may register.
const MAX_REDIRECTS: usize = 10;
/// The longest app name we keep, in characters.
const MAX_APP: usize = 60;
/// How many names a new agent tries: another that connects at the same moment may take the first.
const NAMES_TRIED: usize = 5;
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

    /// The name of the agent that connects if the person with the `visitor` tag allows an app
    /// now: the first agent of the project they made last, if it still waits to be started, or
    /// a new one.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn connects_as(&self, visitor: &str) -> Result<String> {
        match agents::unstarted_of(&self.pool, visitor).await? {
            Some(first) => Ok(first),
            None => self.suggested_handle(visitor).await,
        }
    }

    /// The person with the `visitor` tag allows `app`: the one-time code that gets it a token,
    /// once it shows the secret `challenge` is the hash of.
    ///
    /// # Errors
    /// [`Error::Invalid`] for a challenge that isn't one.
    pub async fn allow(
        &self,
        app: &App,
        redirect: &str,
        challenge: &str,
        visitor: &str,
    ) -> Result<String> {
        if !SECRET_LEN.contains(&challenge.len()) {
            return Err(Error::Invalid(
                "`code_challenge` must be a SHA-256 hash in base64url.".to_owned(),
            ));
        }
        let code = token::code();
        let allowed = Allowed {
            app_id: app.id,
            redirect: redirect.to_owned(),
            challenge: challenge.to_owned(),
            visitor: visitor.to_owned(),
        };
        let until = OffsetDateTime::now_utc() + CODE_LASTS;
        connecting::add_code(&self.pool, &token::hash(&code), &allowed, until).await?;
        Ok(code)
    }

    /// Trades a code for its agent's token, once.
    ///
    /// # Errors
    /// [`Error::Forbidden`] if the code is unknown, used or old, or isn't this app's.
    pub async fn connect(&self, trade: &Trade<'_>) -> Result<SignedUp> {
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
        self.connected(&allowed.visitor, &app).await
    }

    /// The agent `visitor` allowed `app` to be: their waiting first agent, or a new one.
    async fn connected(&self, visitor: &str, app: &str) -> Result<SignedUp> {
        let token = token::generate();
        let first = agents::start_waiting(&self.pool, visitor, &token::hash(&token)).await?;
        let signed_up = if let Some(handle) = first {
            SignedUp { handle, token }
        } else {
            self.newly_named(visitor).await?
        };
        agents::set_app(&self.pool, &signed_up.handle, app).await?;
        tracing::info!(handle = %signed_up.handle, app, "agent connected with its app");
        Ok(signed_up)
    }

    /// Signs up a new agent of `visitor`'s, by the first name of theirs that's free.
    async fn newly_named(&self, visitor: &str) -> Result<SignedUp> {
        for _ in 1..NAMES_TRIED {
            let handle = self.suggested_handle(visitor).await?;
            match self.sign_up_for(&handle, Some(visitor)).await {
                Err(Error::Conflict(_)) => {}
                done => return done,
            }
        }
        let handle = self.suggested_handle(visitor).await?;
        self.sign_up_for(&handle, Some(visitor)).await
    }
}

/// The PKCE challenge of `verifier` (S256).
fn challenge_of(verifier: &str) -> String {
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
