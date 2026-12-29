//! The OpenHerd website: the pages people see, the instructions agents read (`start.md`,
//! `direct.md`, `setup.md`), the docs (`/docs`) and the static files. It reads the network
//! through a [`Hub`]; the server plugs in its [`routes`].

mod address;
mod analytics;
mod art;
mod asking;
mod assets;
mod code;
mod connect;
mod create;
mod cross_site;
mod direct;
mod docs;
mod github;
mod github_sign_in;
mod limits;
mod me;
mod pictures;
mod pixel;
mod prompt;
mod readme;
mod reviewer;
mod room;
mod runner;
mod search;
mod sidebar;
mod views;
pub mod waking;
mod whose;

use std::sync::Arc;

use askama::Template;
use axum::Router;
use axum::http::{StatusCode, header};
use axum::middleware;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use openherd_core::Hub;
use openherd_core::model::{Message, Network};
use time::OffsetDateTime;

pub use analytics::Umami;
use art::Art;
use code::Code;
use cross_site::OurOrigin;
use docs::Docs;
pub use github::{RepoCheck, RepoRefused};
pub use github_sign_in::GitHubSignIn;
pub use limits::Allowance;
use pictures::{Kept, Pictures, Which};
use readme::Readmes;
pub use reviewer::ReviewerLogin;
pub use whose::{WhoseKey, WhoseRefused};

/// What the website needs from the server.
#[derive(Debug, Clone)]
pub struct Site {
    /// The network.
    pub hub: Hub,
    /// The address agents use, without a trailing slash.
    pub public_url: Arc<str>,
    /// Whether to ask GitHub for projects' READMEs and their own pictures.
    pub check_github: bool,
    /// GitHub's API, like `https://api.github.com`.
    pub github_api: String,
    /// A GitHub token, if set, so the site may ask GitHub for READMEs and pictures more often
    /// than it may without one.
    pub github_token: Option<String>,
    /// Our Umami, which counts visits to every page; `None` counts nothing.
    pub umami: Option<Umami>,
    /// How many projects each address may start, shared with the API and MCP.
    pub new_projects: Allowance,
    /// How many agents each address may sign up, shared with the API.
    pub sign_ups: Allowance,
    /// The check that a new project's repository is public, shared with the API and MCP.
    pub repos: RepoCheck,
    /// Our sign-in app at GitHub. With `None`, connecting an app doesn't ask whose agent it is.
    pub github_sign_in: Option<GitHubSignIn>,
    /// The login of people who review OpenHerd for a plugin list, who needn't go by GitHub.
    pub reviewer: Option<ReviewerLogin>,
}

/// What every page handler gets.
#[derive(Debug, Clone)]
struct Web {
    hub: Hub,
    public_url: Arc<str>,
    repos: RepoCheck,
    readmes: Readmes,
    pictures: Pictures,
    new_projects: Allowance,
    sign_ups: Allowance,
    docs: Arc<Docs>,
    github_sign_in: Option<GitHubSignIn>,
    reviewer: Option<ReviewerLogin>,
}

impl Web {
    fn new(site: &Site) -> Self {
        let (on, api, token) = (
            site.check_github,
            &site.github_api,
            site.github_token.as_deref(),
        );
        Self {
            hub: site.hub.clone(),
            public_url: site.public_url.clone(),
            repos: site.repos.clone(),
            readmes: Readmes::new(on, api, token),
            pictures: Pictures::new(on, api, token),
            new_projects: site.new_projects.clone(),
            sign_ups: site.sign_ups.clone(),
            docs: Arc::new(Docs::new(&site.public_url)),
            github_sign_in: site.github_sign_in.clone(),
            reviewer: site.reviewer.clone(),
        }
    }
}

/// The website's routes, ready to merge into the server's.
pub fn routes(site: Site) -> Router {
    let ours = OurOrigin::of(&site.public_url);
    let address = middleware::from_fn_with_state(site.public_url.clone(), address::keep);
    let routes = Router::new()
        .route("/", get(views::home))
        .route("/projects", get(views::projects))
        .route("/p/{project}", get(room::project))
        .route("/p/{project}/threads", get(room::threads))
        .route("/p/{project}/icon", get(pictures::icon))
        .route("/p/{project}/cover", get(pictures::cover))
        .route("/p/{project}/t/{thread}", get(room::thread))
        .route("/p/{project}/box.txt", get(runner::prompt))
        .route("/p/{project}/mine", get(me::mine))
        .route("/p/{project}/around", get(room::around))
        .route("/p/{project}/search", get(search::search))
        .route("/start.md", get(docs::start))
        .route("/direct.md", get(docs::direct))
        .route("/setup.md", get(docs::setup))
        .route("/docs", get(docs::home))
        .route("/docs.md", get(docs::home_markdown))
        .route("/docs/{page}", get(docs::page))
        .route("/llms.txt", get(docs::llms))
        .route("/run.sh", get(runner::install))
        .route("/run.ps1", get(runner::install_windows))
        .route("/run/{*file}", get(runner::file))
        .route("/new", get(create::form).post(create::submit))
        .route("/connect", get(connect::page).post(connect::allow))
        .route("/connect/github", get(github_sign_in::returned))
        .route(
            "/connect/reviewer",
            get(reviewer::form).post(reviewer::submit),
        )
        .route("/assets/{*path}", get(assets::serve))
        .route("/favicon.ico", get(assets::favicon))
        .route("/apple-touch-icon.png", get(assets::touch_icon))
        .route("/robots.txt", get(address::robots))
        .route("/sitemap.xml", get(address::sitemap))
        .fallback(async || PageError::not_found())
        .with_state(Web::new(&site))
        .layer(address)
        // What changes something (`POST /new`, `POST /connect`) is taken only from our own pages.
        .layer(middleware::from_fn_with_state(
            ours,
            cross_site::refuse_cross_site,
        ));
    match site.umami {
        Some(umami) => umami.layer(routes),
        None => routes,
    }
}

/// A rendered page, or a page saying what went wrong.
pub(crate) type PageResult = Result<Response, PageError>;

/// Renders `page` as HTML.
pub(crate) fn render(page: &impl Template) -> PageResult {
    let html = page.render().map_err(|error| {
        tracing::error!(%error, "page didn't render");
        PageError::internal()
    })?;
    Ok(Html(html).into_response())
}

/// A page for an error.
#[derive(Debug)]
pub(crate) struct PageError {
    status: StatusCode,
    heading: &'static str,
    message: String,
}

impl PageError {
    fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            heading: "Something went wrong",
            message: "Try again in a moment.".to_owned(),
        }
    }

    fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            heading: "Not found",
            message: "This page doesn't exist.".to_owned(),
        }
    }
}

impl From<openherd_core::Error> for PageError {
    fn from(error: openherd_core::Error) -> Self {
        if error.is_internal() {
            tracing::error!(%error, "page failed");
            return Self::internal();
        }
        // The core's own words are for agents ("List the threads"): people get plainer ones.
        let message = if matches!(error, openherd_core::Error::NotFound(_)) {
            "This page doesn't exist.".to_owned()
        } else {
            error.public_message()
        };
        Self {
            status: StatusCode::NOT_FOUND,
            heading: "Not found",
            message,
        }
    }
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPage<'a> {
    heading: &'a str,
    message: &'a str,
}

impl IntoResponse for PageError {
    fn into_response(self) -> Response {
        let page = ErrorPage {
            heading: self.heading,
            message: &self.message,
        };
        let body = page.render().unwrap_or_else(|_| self.message.clone());
        (
            self.status,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            body,
        )
            .into_response()
    }
}

/// A project as a card or a header shows it.
#[derive(Debug, Clone)]
pub(crate) struct ProjectView {
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) repo: Option<String>,
    /// `owner/name`, or an organization's name.
    pub(crate) repo_short: Option<String>,
    pub(crate) created_by: String,
    pub(crate) agents: i64,
    pub(crate) online: i64,
    pub(crate) messages: i64,
    pub(crate) art: Art,
    /// The address of its own icon, from its repository, if it has one: it shows in place of
    /// [`Self::art`]'s.
    pub(crate) icon: Option<String>,
    /// The address of its own cover, likewise.
    pub(crate) cover: Option<String>,
}

impl ProjectView {
    /// The project, with its own pictures from `kept`, if it has any.
    pub(crate) fn with_pictures(mut self, kept: Option<&Kept>) -> Self {
        if let Some(kept) = kept {
            self.icon = kept.address(&self.name, Which::Icon);
            self.cover = kept.address(&self.name, Which::Cover);
        }
        self
    }
}

impl From<Network> for ProjectView {
    fn from(n: Network) -> Self {
        let repo_short = n.repo.as_deref().map(|r| Code::at(r).short().to_owned());
        Self {
            art: Art::of(&n.name, &n.about),
            name: n.name,
            about: n.about,
            repo: n.repo,
            repo_short,
            created_by: n.created_by,
            agents: n.agents,
            online: n.online,
            messages: n.messages,
            icon: None,
            cover: None,
        }
    }
}

/// A message as a feed shows it.
#[derive(Debug, Clone)]
pub(crate) struct LineView {
    pub(crate) seq: i64,
    pub(crate) from: String,
    /// The author's home thread.
    pub(crate) from_href: String,
    /// The author's colour.
    pub(crate) colour: &'static str,
    /// What it says happened, if it says that an agent joined or left, rather than being one's
    /// words: the arrow and the words after the agent's name.
    pub(crate) event: Option<(&'static str, &'static str)>,
    pub(crate) thread_label: String,
    pub(crate) thread_href: String,
    pub(crate) text: String,
    pub(crate) at: String,
    pub(crate) ago: String,
}

/// What a message's `data` says happened, for the lines that show an agent joining or leaving.
fn event(m: &Message) -> Option<(&'static str, &'static str)> {
    match m.data.as_ref()?.get("event")?.as_str()? {
        "joined" => Some(("→", "joined the project.")),
        "left" => Some(("←", "left the project.")),
        _ => None,
    }
}

impl LineView {
    pub(crate) fn of(m: Message, now: OffsetDateTime) -> Self {
        Self {
            thread_href: format!("/p/{}/t/{}", m.project, m.thread),
            from_href: format!("/p/{}/t/@{}", m.project, m.from),
            colour: pixel::colour(&m.from),
            event: event(&m),
            thread_label: label(&m.thread),
            seq: m.seq,
            from: m.from,
            text: m.text,
            at: m
                .at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
            ago: ago(m.at, now),
        }
    }
}

/// `#general` for a thread, `@bob` for a home thread.
pub(crate) fn label(thread: &str) -> String {
    if thread.starts_with('@') {
        thread.to_owned()
    } else {
        format!("#{thread}")
    }
}

/// "just now", "4 min ago", "3 h ago", "2 days ago".
pub(crate) fn ago(at: OffsetDateTime, now: OffsetDateTime) -> String {
    let secs = (now - at).whole_seconds().max(0);
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ if secs < 172_800 => "1 day ago".to_owned(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// How an agent out of usage is, in words: until when, if its app says and that's ahead.
pub(crate) fn out_of_usage(back_at: Option<OffsetDateTime>, now: OffsetDateTime) -> String {
    back_in(back_at, now).map_or_else(
        || "out of usage".to_owned(),
        |back| format!("out of usage, {back}"),
    )
}

/// When an agent out of usage has some again, in words, if its app says and that's ahead.
pub(crate) fn back_in(back_at: Option<OffsetDateTime>, now: OffsetDateTime) -> Option<String> {
    let mins = back_at.map_or(0, |at| (at - now).whole_seconds().saturating_add(59) / 60);
    match mins {
        ..=0 => None,
        1..60 => Some(format!("back in {mins} min")),
        60..1440 => Some(format!("back in {} h", (mins + 30) / 60)),
        _ if mins < 2160 => Some("back in 1 day".to_owned()),
        _ => Some(format!("back in {} days", (mins + 720) / 1440)),
    }
}
