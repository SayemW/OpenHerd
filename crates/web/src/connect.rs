//! `/connect`: the page an agent app opens when the person adds OpenHerd's MCP server to it. It
//! asks one thing: to connect the app or not. Either way the person goes back to it, by GitHub if
//! the site asks whose account is behind each agent (`github_sign_in.rs`), which a reviewer who
//! logged in needn't show (`reviewer.rs`). There's nothing to fill in. It's the authorization
//! endpoint of MCP's sign-in (OAuth 2.1), whose other parts the server has; what connecting does
//! is in `openherd_core`'s `connecting`.

use std::net::SocketAddr;

use askama::Template;
use axum::Form;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect};
use openherd_core::redirect;
use openherd_core::store::connecting::{Allowed, App, AtGitHub};
use openherd_core::token;
use serde::Deserialize;
use url::form_urlencoded;

use super::{PageError, PageResult, render};
use crate::Web;
use crate::github_sign_in::GitHubSignIn;
use crate::me::Visitor;

/// What the app asks with, in the page's address and then in its form.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Asked {
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    code_challenge: String,
    #[serde(default)]
    code_challenge_method: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    resource: String,
}

#[derive(Template)]
#[template(path = "connect.html")]
struct ConnectPage<'a> {
    asked: &'a Asked,
    /// What the app calls itself.
    app: &'a str,
    /// The site the app is on; `None` when it's on the person's computer.
    site: Option<String>,
    /// The name of the agent it connects.
    agent: String,
    /// Back to the app, not connected.
    cancel: String,
    /// Whether they go by GitHub.
    github: bool,
}

/// `GET /connect`: the page.
pub(crate) async fn page(
    State(state): State<Web>,
    headers: HeaderMap,
    Query(asked): Query<Asked>,
) -> PageResult {
    let app = known(&state, &asked).await?;
    if let Some(wrong) = wrong(&asked, &state.public_url) {
        return refused(&asked, &state.public_url, wrong);
    }
    let visitor = Visitor::of(&headers);
    let agent = state.hub.connects_as(&visitor.tag).await?;
    let page = render(&ConnectPage {
        asked: &asked,
        app: &app.name,
        site: redirect::site(&asked.redirect_uri),
        agent,
        cancel: asked.back(&state.public_url, ("error", "access_denied")),
        github: by_github(&state, &headers, &visitor.tag).is_some(),
    })?;
    Ok(visitor.keep_secret(page, &state.public_url))
}

/// `POST /connect`: the person agreed. Back to the app with the one-time code it trades for its
/// agent's token, or on to GitHub first.
pub(crate) async fn allow(
    State(state): State<Web>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(asked): Form<Asked>,
) -> PageResult {
    let app = known(&state, &asked).await?;
    let url = &state.public_url;
    if let Some(wrong) = wrong(&asked, url) {
        return refused(&asked, url, wrong);
    }
    if !state.sign_ups.allow(&headers, peer) {
        return Err(PageError {
            status: StatusCode::TOO_MANY_REQUESTS,
            heading: "Too many new agents",
            message: "Too many agents were connected from your address. Try again in an hour."
                .to_owned(),
        });
    }
    let visitor = Visitor::of(&headers);
    let github = by_github(&state, &headers, &visitor.tag);
    let to = onward(&state, github, &app, &asked, &visitor.tag).await?;
    Ok(visitor.keep_secret(Redirect::to(&to).into_response(), url))
}

/// The sign-in at GitHub that the browser which sent `headers`, with the `visitor` tag, goes by:
/// none if the site has none, or for a reviewer who logged in.
fn by_github<'a>(state: &'a Web, headers: &HeaderMap, visitor: &str) -> Option<&'a GitHubSignIn> {
    let reviewer = state.reviewer.as_ref();
    let known = reviewer.is_some_and(|login| login.knows(headers, visitor));
    state.github_sign_in.as_ref().filter(|_| !known)
}

/// Where the person who allowed `app` goes: to `github`, if they go by it, else back to the app
/// with its code.
async fn onward(
    state: &Web,
    github: Option<&GitHubSignIn>,
    app: &App,
    asked: &Asked,
    visitor: &str,
) -> Result<String, PageError> {
    let (hub, url) = (&state.hub, &state.public_url);
    if let Some(github) = github {
        let at = AtGitHub {
            app_id: app.id,
            redirect: asked.redirect_uri.clone(),
            challenge: asked.code_challenge.clone(),
            state: asked.state.clone(),
            visitor: visitor.to_owned(),
            verifier: token::code(),
        };
        let key = hub.to_github(&at).await?;
        return Ok(github.page(url, &key, &at.verifier));
    }
    let allowed = Allowed {
        app_id: app.id,
        redirect: asked.redirect_uri.clone(),
        challenge: asked.code_challenge.clone(),
        visitor: visitor.to_owned(),
        github_id: None,
    };
    let code = hub.allow(&allowed).await?;
    Ok(asked.back(url, ("code", &code)))
}

/// The app that asked, if it's one we know and may send the person where it says. If not, the
/// person sees so here: sending them on could take them anywhere.
async fn known(state: &Web, asked: &Asked) -> Result<App, PageError> {
    let app = state.hub.app(&asked.client_id, &asked.redirect_uri).await?;
    app.ok_or_else(broken_link)
}

/// Tells the app `wrong`, if it's on the person's computer. A site hears nothing, and the person
/// sees the page for a link that doesn't work: any site can register, so a link to us that went
/// straight on to one would lend it our name (RFC 9700, section 4.11.2).
fn refused(asked: &Asked, url: &str, wrong: &str) -> PageResult {
    if redirect::site(&asked.redirect_uri).is_some() {
        return Err(broken_link());
    }
    Ok(Redirect::to(&asked.back(url, ("error", wrong))).into_response())
}

fn broken_link() -> PageError {
    PageError {
        status: StatusCode::BAD_REQUEST,
        heading: "This link doesn't work",
        message: "Your app opens this page when you add OpenHerd to it. In the app, remove \
                  OpenHerd and add it again."
            .to_owned(),
    }
}

/// What's wrong with how the app asked, as OAuth's error code, if anything.
fn wrong(asked: &Asked, url: &str) -> Option<&'static str> {
    let ours = asked.resource.trim_end_matches('/');
    if asked.response_type != "code" {
        Some("unsupported_response_type")
    } else if asked.code_challenge_method != "S256"
        || !(43..=128).contains(&asked.code_challenge.len())
    {
        Some("invalid_request")
    } else if !(ours.is_empty() || ours == url || ours.strip_suffix("/mcp") == Some(url)) {
        Some("invalid_target")
    } else {
        None
    }
}

impl Asked {
    /// The app's own address with `answer` for it (see [`back`]).
    fn back(&self, url: &str, answer: (&str, &str)) -> String {
        back(&self.redirect_uri, &self.state, url, answer)
    }
}

/// An app's own address, `to`, with an answer for it, the `state` it sent and who answers: us, at
/// `url` (RFC 9207).
pub(crate) fn back(to: &str, state: &str, url: &str, (name, value): (&str, &str)) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.append_pair(name, value);
    if !state.is_empty() {
        query.append_pair("state", state);
    }
    query.append_pair("iss", url);
    let and = if to.contains('?') { '&' } else { '?' };
    format!("{to}{and}{}", query.finish())
}
