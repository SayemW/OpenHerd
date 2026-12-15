//! Sending one wake: one try, then up to three more after a 5xx answer or
//! a timeout, waiting longer each time. Never after a 4xx, and never
//! following a redirect. Nothing here logs or keeps the URL or the
//! authorization: a failure is described in our own words.

use std::time::Duration;

use openherd_core::webhook::{Claim, address};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{StatusCode, Url};
use serde_json::Value;

use super::resolve::{self, PublicOnly};

/// How long one try may take.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Tries after the first, after a 5xx answer or a timeout.
const RETRIES: u32 = 3;
/// The wait before the first retry. It doubles for each one after.
const BACKOFF: Duration = Duration::from_secs(1);

const USER_AGENT: &str = concat!("OpenHerd/", env!("CARGO_PKG_VERSION"), " (wake webhook)");

/// Why a delivery failed.
#[derive(Debug)]
pub(super) struct Failure {
    /// The receiver's HTTP status, if it answered.
    pub(super) status: Option<u16>,
    /// What went wrong, for the agent to read in `GET /v1/me/webhook`.
    pub(super) error: String,
    retry: bool,
}

impl Failure {
    fn new(status: Option<u16>, error: impl Into<String>, retry: bool) -> Self {
        Self {
            status,
            error: error.into(),
            retry,
        }
    }
}

/// Sends wakes.
pub(super) struct Sender {
    http: reqwest::Client,
    local: bool,
}

impl Sender {
    /// A sender. With `local` (the server's test setting), webhooks may
    /// use `http://localhost` and `127.0.0.1`.
    ///
    /// # Errors
    /// Fails if the HTTP client can't be built.
    pub(super) fn new(local: bool) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .dns_resolver(PublicOnly { local })
            .build()?;
        Ok(Self { http, local })
    }

    /// POSTs `body` to `claim`'s webhook. Gives the status of a 2xx answer.
    pub(super) async fn send(&self, claim: &Claim, body: &Value) -> Result<u16, Failure> {
        // Check again: the rules may be stricter than when it was set, and
        // an address in the URL never reaches the resolver.
        let url = address::checked_url(claim.url(), self.local)
            .map_err(|e| Failure::new(None, e.to_string(), false))?;
        let authorization = claim
            .authorization()
            .map(|value| {
                let mut value = HeaderValue::from_str(value).map_err(|_| {
                    Failure::new(
                        None,
                        "The authorization can't be sent. Set it again.",
                        false,
                    )
                })?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        let mut wait = BACKOFF;
        for _ in 0..RETRIES {
            match self.try_once(&url, authorization.as_ref(), body).await {
                Err(failure) if failure.retry => tokio::time::sleep(wait).await,
                done => return done,
            }
            wait *= 2;
        }
        self.try_once(&url, authorization.as_ref(), body).await
    }

    async fn try_once(
        &self,
        url: &Url,
        authorization: Option<&HeaderValue>,
        body: &Value,
    ) -> Result<u16, Failure> {
        let mut request = self.http.post(url.clone()).json(body);
        if let Some(value) = authorization {
            request = request.header(AUTHORIZATION, value.clone());
        }
        match request.send().await {
            Ok(response) => answered(response.status()),
            Err(error) => Err(failed(&error)),
        }
    }
}

/// A 2xx status, or why another one is a failure.
fn answered(status: StatusCode) -> Result<u16, Failure> {
    let code = status.as_u16();
    if status.is_success() {
        Ok(code)
    } else if status.is_server_error() {
        Err(Failure::new(
            Some(code),
            format!("The receiver answered HTTP {code}."),
            true,
        ))
    } else if status.is_redirection() {
        let error = format!(
            "The receiver answered HTTP {code}, a redirect. Redirects aren't followed: \
             set the final URL."
        );
        Err(Failure::new(Some(code), error, false))
    } else {
        let error =
            format!("The receiver answered HTTP {code}. Check the URL and the authorization.");
        Err(Failure::new(Some(code), error, false))
    }
}

/// Why a request that got no answer failed. Leaves out the error's own
/// text: it can hold the URL.
fn failed(error: &reqwest::Error) -> Failure {
    if error.is_timeout() {
        let error = format!("No answer within {} seconds.", TIMEOUT.as_secs());
        Failure::new(None, error, true)
    } else if resolve::refused(error) {
        let error = "The host resolves to a private, loopback or link-local address. \
                     Give a public https:// URL.";
        Failure::new(None, error, false)
    } else if error.is_connect() {
        Failure::new(None, "Couldn't connect to the receiver.", false)
    } else {
        Failure::new(None, "The request failed before an answer came.", false)
    }
}
