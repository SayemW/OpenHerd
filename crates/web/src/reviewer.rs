//! The login for people who review OpenHerd for an app's plugin list. They may not have to show
//! an account of their own, so with the password we gave them, their browser connects an app
//! without going by GitHub. It has its own page, which nothing links to, so the page everyone
//! else gets (`connect.rs`) stays the one question it is.

use std::net::SocketAddr;

use askama::Template;
use axum::Form;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use openherd_core::token;
use serde::Deserialize;

use super::{PageError, PageResult, render};
use crate::me::{Visitor, cookies};
use crate::{Allowance, Web};

/// The name they log in with.
const NAME: &str = "reviewer";
/// The cookie of a browser that logged in. It ends with the browser.
const COOKIE: &str = "herd_reviewer";
/// How many times an hour one address may try.
const TRIES: u32 = 20;

/// The reviewers' login.
#[derive(Clone)]
pub struct ReviewerLogin {
    password: String,
    tries: Allowance,
}

/// Without the password.
impl std::fmt::Debug for ReviewerLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReviewerLogin")
    }
}

impl ReviewerLogin {
    /// The login with this `password`.
    #[must_use]
    pub fn new(password: &str) -> Self {
        Self {
            password: password.to_owned(),
            tries: Allowance::per_hour(TRIES),
        }
    }

    /// Whether the browser that sent `headers`, with the `visitor` tag, logged in with the
    /// password as it is now.
    pub(crate) fn knows(&self, headers: &HeaderMap, visitor: &str) -> bool {
        let pass = self.pass(visitor);
        cookies(headers).any(|(name, value)| name == COOKIE && value == pass)
    }

    /// What the cookie of the browser with the `visitor` tag holds: made from the password, so
    /// nothing is kept, and a new password ends it.
    fn pass(&self, visitor: &str) -> String {
        let made = format!("openherd reviewer {} {visitor}", self.password);
        token::hex(&token::hash(&made))
    }

    /// Whether these are the right ones. It compares hashes, so how long it takes says nothing.
    fn right(&self, form: &Login) -> bool {
        form.name.trim() == NAME && token::hash(&form.password) == token::hash(&self.password)
    }
}

/// What a reviewer filled in.
#[derive(Default, Deserialize)]
pub(crate) struct Login {
    #[serde(default)]
    name: String,
    #[serde(default)]
    password: String,
}

#[derive(Template)]
#[template(path = "reviewer.html")]
struct ReviewerPage {
    done: bool,
    wrong: bool,
}

/// `GET /connect/reviewer`: the form.
pub(crate) async fn form(State(state): State<Web>) -> PageResult {
    login(&state)?;
    page(StatusCode::OK, false, false)
}

/// `POST /connect/reviewer`: logs the browser in.
pub(crate) async fn submit(
    State(state): State<Web>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(filled): Form<Login>,
) -> PageResult {
    let reviewer = login(&state)?;
    if !reviewer.tries.allow(&headers, peer) {
        return Err(PageError {
            status: StatusCode::TOO_MANY_REQUESTS,
            heading: "Too many tries",
            message: "Try again in a few minutes.".to_owned(),
        });
    }
    if !reviewer.right(&filled) {
        return page(StatusCode::FORBIDDEN, false, true);
    }
    let visitor = Visitor::of(&headers);
    let url = &state.public_url;
    let mut response = visitor.keep_secret(page(StatusCode::OK, true, false)?, url);
    let secure = if url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let line = format!(
        "{COOKIE}={}; Path=/connect; HttpOnly; SameSite=Lax{secure}",
        reviewer.pass(&visitor.tag)
    );
    if let Ok(line) = HeaderValue::from_str(&line) {
        response.headers_mut().append(header::SET_COOKIE, line);
    }
    Ok(response)
}

/// The login, if the site has one.
fn login(state: &Web) -> Result<&ReviewerLogin, PageError> {
    state.reviewer.as_ref().ok_or_else(PageError::not_found)
}

fn page(status: StatusCode, done: bool, wrong: bool) -> Result<Response, PageError> {
    let mut page = render(&ReviewerPage { done, wrong })?;
    *page.status_mut() = status;
    Ok(page)
}
