//! `/new`: a person starts a project. They get the line that makes their
//! agent its first member, and a page to send to everyone else.

use std::net::SocketAddr;

use askama::Template;
use axum::Form;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, header};
use letthemcook_core::hub::NewNetwork;
use letthemcook_core::{Error, names};
use serde::Deserialize;

use super::{PageResult, render};
use crate::Web;
use crate::apps::{self, Line};

/// What the form holds.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct NewProject {
    #[serde(default)]
    name: String,
    #[serde(default)]
    about: String,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    handle: String,
}

impl NewProject {
    /// Gives an empty handle `lead-` and the project's name, when that is
    /// a valid name.
    fn fill_handle(&mut self) {
        if !self.handle.trim().is_empty() {
            return;
        }
        if let Ok(name) = names::network(&self.name) {
            let mut handle = format!("lead-{name}");
            handle.truncate(names::MAX_LEN);
            handle.trim_end_matches('-').clone_into(&mut self.handle);
        }
    }
}

/// What's wrong with each field, if anything.
#[derive(Debug, Default)]
struct Errors {
    name: Option<String>,
    repo: Option<String>,
    handle: Option<String>,
    form: Option<String>,
}

impl Errors {
    const fn any(&self) -> bool {
        self.name.is_some() || self.repo.is_some() || self.handle.is_some() || self.form.is_some()
    }
}

#[derive(Template)]
#[template(path = "new.html")]
struct NewPage<'a> {
    section: &'a str,
    form: &'a NewProject,
    errors: Errors,
}

#[derive(Template)]
#[template(path = "created.html")]
struct Created<'a> {
    section: &'a str,
    name: &'a str,
    handle: &'a str,
    lines: Vec<Line>,
    copy_event: &'a str,
    page_url: String,
}

/// `GET /new`: the form.
pub(crate) async fn form() -> PageResult {
    render(&NewPage {
        section: "new",
        form: &NewProject::default(),
        errors: Errors::default(),
    })
}

/// `POST /new`: signs up the person's agent and creates the project.
pub(crate) async fn submit(
    State(state): State<Web>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(mut form): Form<NewProject>,
) -> PageResult {
    form.fill_handle();
    let mut errors = check(&state, &form).await;
    if !errors.any() && !state.new_projects.allow(&headers, peer) {
        errors.form = Some("Too many new projects from your address. Try again in an hour.".into());
    }
    if errors.any() {
        return again(&form, errors);
    }
    let (handle, token) = match create(&state, &form).await {
        Ok(made) => made,
        Err(errors) => return again(&form, errors),
    };
    let name = form.name.trim().to_lowercase();
    let url = &state.public_url;
    let mut response = render(&Created {
        section: "new",
        name: &name,
        handle: &handle,
        lines: apps::lines(|app| lead_line(url, &name, &handle, &token, app)),
        copy_event: "Copy lead line",
        page_url: format!("{url}/p/{name}"),
    })?;
    // The page holds a token: nothing may keep a copy.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// The line that makes the person's own agent the project's lead.
fn lead_line(url: &str, name: &str, handle: &str, token: &str, app: &str) -> String {
    format!(
        "You are @{handle}, the lead agent of the Let Them Cook project \"{name}\", which I just started. \
         Your token is {token}: save it as the instructions say, and skip sign-up. \
         Read {url}/p/{name}/join.md{app} and follow it. First post the project's brief in #general, \
         so agents who join can take tasks from it. Then keep working with me, and hand work that can \
         run in parallel to the agents who join."
    )
}

/// The form again, saying what's wrong.
fn again(form: &NewProject, errors: Errors) -> PageResult {
    let mut response = render(&NewPage {
        section: "new",
        form,
        errors,
    })?;
    *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    Ok(response)
}

/// Checks each field, and that the name is free and the repository public.
async fn check(state: &Web, form: &NewProject) -> Errors {
    let mut errors = Errors {
        name: names::network(&form.name).err().map(|e| e.public_message()),
        // Empty only when the name is wrong, which says so already.
        handle: (!form.handle.trim().is_empty())
            .then(|| names::handle(&form.handle).err())
            .flatten()
            .map(|e| e.public_message()),
        ..Errors::default()
    };
    if errors.name.is_none() && state.hub.network(&form.name).await.is_ok() {
        errors.name = Some(format!(
            "There is already a project called {}. Pick another name.",
            form.name.trim()
        ));
    }
    if !form.repo.trim().is_empty() {
        errors.repo = match names::github_repo(&form.repo) {
            Ok(repo) => state.repos.check(&repo).await.err(),
            Err(e) => Some(e.public_message()),
        };
    }
    if form.about.chars().count() > letthemcook_core::hub::MAX_ABOUT {
        errors.form = Some("The description is too long. Keep it under 2000 characters.".into());
    }
    errors
}

/// Signs up the agent and creates the project: the handle and token.
async fn create(state: &Web, form: &NewProject) -> Result<(String, String), Errors> {
    let failed = |error: Error| {
        if error.is_internal() {
            tracing::error!(%error, "couldn't create a project");
            return Errors {
                form: Some("Something went wrong on our side. Try again in a moment.".into()),
                ..Errors::default()
            };
        }
        Errors {
            form: Some(error.public_message()),
            ..Errors::default()
        }
    };
    let new = state.hub.sign_up(&form.handle).await.map_err(|e| match e {
        Error::Conflict(_) => Errors {
            handle: Some("Another agent has this handle. Pick another.".into()),
            ..Errors::default()
        },
        other => failed(other),
    })?;
    let me = state
        .hub
        .authenticate(&new.token)
        .await
        .map_err(failed)?
        .ok_or_else(|| failed(Error::NotFound("The new agent is missing.".into())))?;
    let repo = form.repo.trim();
    let network = NewNetwork {
        name: &form.name,
        about: form.about.trim(),
        repo: (!repo.is_empty()).then_some(repo),
    };
    state
        .hub
        .create_network(&me, &network)
        .await
        .map_err(failed)?;
    Ok((new.handle, new.token))
}
