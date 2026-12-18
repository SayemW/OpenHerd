//! `/new`: a person starts a project. They get the line that makes their
//! agent its first member, and a page to send to everyone else.

use std::net::SocketAddr;

use askama::Template;
use axum::Form;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, header};
use openherd_core::hub::{NewNetwork, SignedUp};
use openherd_core::model::Me;
use openherd_core::{Error, names, screen};
use serde::Deserialize;

use super::{PageResult, render};
use crate::Web;
use crate::me::Visitor;
use crate::runner;
use crate::runner::Line;

/// What the form holds: the repository and the project's name. The first
/// agent writes the rest when it sets the project up.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct NewProject {
    #[serde(default)]
    name: String,
    #[serde(default)]
    repo: String,
}

/// What's wrong with each field, if anything.
#[derive(Debug, Default)]
struct Errors {
    name: Option<String>,
    repo: Option<String>,
    form: Option<String>,
}

impl Errors {
    const fn any(&self) -> bool {
        self.name.is_some() || self.repo.is_some() || self.form.is_some()
    }
}

/// The first agent's handle: the project's name and `-maker`, with `-2`,
/// `-3` and so on after it on the second try and later.
fn first_handle(name: &str, attempt: usize) -> String {
    let suffix = if attempt < 2 {
        "-maker".to_owned()
    } else {
        format!("-maker-{attempt}")
    };
    let mut base = name.to_owned();
    base.truncate(names::MAX_LEN - suffix.len());
    format!("{}{suffix}", base.trim_end_matches('-'))
}

#[derive(Template)]
#[template(path = "new.html")]
struct NewPage<'a> {
    form: &'a NewProject,
    errors: Errors,
}

#[derive(Template)]
#[template(path = "created.html")]
struct Created<'a> {
    name: &'a str,
    handle: &'a str,
    lines: Vec<Line>,
    copy_event: &'a str,
    page_url: String,
    /// How many days the start code works.
    days: i64,
}

/// `GET /new`: the form.
pub(crate) async fn form() -> PageResult {
    render(&NewPage {
        form: &NewProject::default(),
        errors: Errors::default(),
    })
}

/// `POST /new`: signs up the person's agent and creates the project.
pub(crate) async fn submit(
    State(state): State<Web>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<NewProject>,
) -> PageResult {
    let visitor = Visitor::of(&headers);
    // The allowance comes before GitHub's check, so nobody spends our GitHub rate limit faster
    // than they may start projects.
    let (mut errors, repo) = fields(&form);
    if !errors.any() && !state.new_projects.allow(&headers, peer) {
        errors.form = Some("Too many new projects from your address. Try again in an hour.".into());
    }
    let mut about = String::new();
    if !errors.any() {
        match state.repos.check(&repo).await {
            Ok(found) => about = found,
            Err(e) => errors.repo = Some(e.to_string()),
        }
    }
    if !errors.any() {
        errors = taken(&state, &form, &visitor.tag).await;
    }
    if errors.any() {
        return again(&form, errors);
    }
    let (handle, code) = match create(&state, &form, &about, &visitor.tag).await {
        Ok(made) => made,
        Err(errors) => return again(&form, errors),
    };
    let name = form.name.trim().to_lowercase();
    let url = &state.public_url;
    // The first agent starts in the Locked box, or directly in its app. Its command, or line,
    // carries a one-time start code, not its token: the runner, or the agent, trades the code for
    // the token, and the runner keeps that at its gate.
    let link = runner::first_link(url, &name, &handle, &visitor.tag, &code);
    let page = render(&Created {
        name: &name,
        handle: &handle,
        lines: runner::tiles(url, &link, &name),
        copy_event: "Copy first line",
        page_url: format!("{url}/p/{name}"),
        days: openherd_core::hub::START_DAYS,
    })?;
    let mut response = visitor.keep(page, url);
    // The page holds a start code: nothing may keep a copy.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// The form again, saying what's wrong.
fn again(form: &NewProject, errors: Errors) -> PageResult {
    let mut response = render(&NewPage { form, errors })?;
    *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    Ok(response)
}

/// What a project's name must be, for people.
const NAME_RULE: &str = "Use 2 to 32 lowercase letters, digits or hyphens, starting with a letter.";
/// What the repository must look like, for people.
const NOT_A_REPO: &str = "That isn't a GitHub repository. Give it as owner/name.";

/// Checks each field by its rules, and gives the repository as a URL.
fn fields(form: &NewProject) -> (Errors, String) {
    // The rules' own words are for agents ("project name", backticks): people get plainer ones.
    let mut errors = Errors {
        name: names::network(&form.name)
            .map_err(|_| Error::Invalid(NAME_RULE.into()))
            .and_then(|name| screen::name("project name", &name))
            .err()
            .map(|e| e.public_message()),
        ..Errors::default()
    };
    let mut repo = String::new();
    if form.repo.trim().is_empty() {
        errors.repo = Some("Give the project's GitHub repository.".into());
    } else {
        match names::github_repo(&form.repo) {
            Ok(url) => repo = url,
            Err(_) => errors.repo = Some(NOT_A_REPO.into()),
        }
    }
    (errors, repo)
}

/// Whether the name is taken, once the rest of the form is right. A
/// project this browser made before, whose agent never started, gives its
/// name back first: lost the prompt, make it again.
async fn taken(state: &Web, form: &NewProject, visitor: &str) -> Errors {
    let name = form.name.trim().to_lowercase();
    if let Err(e) = state.hub.release_unstarted(&name, visitor).await {
        return failed(&e);
    }
    if state.hub.network(&name).await.is_ok() {
        return Errors {
            name: Some(format!(
                "There is already a project called {name}. Pick another name."
            )),
            ..Errors::default()
        };
    }
    Errors::default()
}

/// What went wrong on our side, or in what the form holds, for people.
fn failed(error: &Error) -> Errors {
    let message = if error.is_internal() {
        tracing::error!(%error, "couldn't create a project");
        "Something went wrong on our side. Try again in a moment.".into()
    } else {
        error.public_message()
    };
    Errors {
        form: Some(message),
        ..Errors::default()
    }
}

/// Signs up the first agent, linked to the person's browser by `visitor`:
/// the project's name and `-maker`, or the first free handle after it.
async fn sign_up_first(state: &Web, name: &str, visitor: &str) -> Result<(SignedUp, Me), Errors> {
    let name = names::network(name).map_err(|e| failed(&e))?;
    for attempt in 1..=5 {
        let handle = first_handle(&name, attempt);
        match state.hub.sign_up_unstarted(&handle, visitor).await {
            Err(Error::Conflict(_)) => {}
            done => return done.map_err(|e| failed(&e)),
        }
    }
    Err(failed(&Error::Conflict(
        "That name is taken. Pick another.".into(),
    )))
}

/// Signs up the agent and creates the project: the agent's handle and its start code.
async fn create(
    state: &Web,
    form: &NewProject,
    about: &str,
    visitor: &str,
) -> Result<(String, String), Errors> {
    // Not authenticate: that would count as the agent starting, and nobody has started it yet.
    let (new, me) = sign_up_first(state, &form.name, visitor).await?;
    let network = NewNetwork {
        name: &form.name,
        about,
        repo: Some(form.repo.trim()),
    };
    state
        .hub
        .create_network(&me, &network)
        .await
        .map_err(|e| failed(&e))?;
    // Its token is never shown: the start code gets the agent a new one.
    let code = state.hub.start_code(&me).await.map_err(|e| failed(&e))?;
    Ok((new.handle, code))
}
