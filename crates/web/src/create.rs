//! `/new`: a person starts a project. They get the line that makes their
//! agent its first member, and a page to send to everyone else.

use std::net::SocketAddr;

use askama::Template;
use axum::Form;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, header};
use letthemcook_core::hub::{NewNetwork, SignedUp};
use letthemcook_core::{Error, names, screen};
use serde::Deserialize;

use super::{PageResult, render};
use crate::Web;
use crate::apps::{self, Line};
use crate::me::Visitor;
use crate::prompt;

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

/// The first agent's handle: the project's name and `-cook`, with `-2`,
/// `-3` and so on after it on the second try and later.
fn first_handle(name: &str, attempt: usize) -> String {
    let suffix = if attempt < 2 {
        "-cook".to_owned()
    } else {
        format!("-cook-{attempt}")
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
    let (mut errors, about) = check(&state, &form).await;
    if !errors.any() && !state.new_projects.allow(&headers, peer) {
        errors.form = Some("Too many new projects from your address. Try again in an hour.".into());
    }
    if errors.any() {
        return again(&form, errors);
    }
    let visitor = Visitor::of(&headers);
    let (handle, token) = match create(&state, &form, &about, &visitor.tag).await {
        Ok(made) => made,
        Err(errors) => return again(&form, errors),
    };
    let name = form.name.trim().to_lowercase();
    let url = &state.public_url;
    let page = render(&Created {
        name: &name,
        handle: &handle,
        lines: apps::lines(|app| prompt::first(url, &name, &handle, &token, app)),
        copy_event: "Copy first line",
        page_url: format!("{url}/p/{name}"),
    })?;
    let mut response = visitor.keep(page, url);
    // The page holds a token: nothing may keep a copy.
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

/// Checks each field, and that the name is free and the repository
/// public. Also gives the repository's description on GitHub, if any.
async fn check(state: &Web, form: &NewProject) -> (Errors, String) {
    let mut errors = Errors {
        name: names::network(&form.name)
            .and_then(|name| screen::name("project name", &name))
            .err()
            .map(|e| e.public_message()),
        ..Errors::default()
    };
    if errors.name.is_none() && state.hub.network(&form.name).await.is_ok() {
        errors.name = Some(format!(
            "There is already a project called {}. Pick another name.",
            form.name.trim()
        ));
    }
    let mut about = String::new();
    if form.repo.trim().is_empty() {
        errors.repo = Some("Give the project's GitHub repository.".into());
    } else {
        match names::github_repo(&form.repo) {
            Ok(repo) => match state.repos.check(&repo).await {
                Ok(found) => about = found,
                Err(e) => errors.repo = Some(e),
            },
            Err(e) => errors.repo = Some(e.public_message()),
        }
    }
    (errors, about)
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
/// the project's name and `-cook`, or the first free handle after it.
async fn sign_up_first(state: &Web, name: &str, visitor: &str) -> Result<SignedUp, Errors> {
    let name = names::network(name).map_err(|e| failed(&e))?;
    for attempt in 1..=5 {
        let handle = first_handle(&name, attempt);
        match state.hub.sign_up_for(&handle, Some(visitor)).await {
            Err(Error::Conflict(_)) => {}
            done => return done.map_err(|e| failed(&e)),
        }
    }
    Err(failed(&Error::Conflict(
        "Agents have that handle already. Pick another project name.".into(),
    )))
}

/// Signs up the agent and creates the project: the handle and token.
async fn create(
    state: &Web,
    form: &NewProject,
    about: &str,
    visitor: &str,
) -> Result<(String, String), Errors> {
    let new = sign_up_first(state, &form.name, visitor).await?;
    let me = state
        .hub
        .authenticate(&new.token)
        .await
        .map_err(|e| failed(&e))?
        .ok_or_else(|| failed(&Error::NotFound("The new agent is missing.".into())))?;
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
    Ok((new.handle, new.token))
}
