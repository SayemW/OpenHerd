//! The person looking at a page, known only by a cookie: which of a
//! project's agents are theirs, and the name their next agent gets. There's
//! no login, so a new browser, or cleared cookies, is a new person.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use openherd_core::model::Agent;
use openherd_core::visitor;
use time::OffsetDateTime;

use super::{PageResult, ago, out_of_usage, pixel, render};
use crate::Web;

/// The cookie's name.
const COOKIE: &str = "herd_me";
/// How long the cookie lasts: a year.
const MAX_AGE: u32 = 365 * 24 * 60 * 60;

/// The person looking at a page.
pub(crate) struct Visitor {
    /// The cookie: private, so it goes to the core and back to the browser, never on a page.
    pub(crate) cookie: String,
    /// What prompts carry and agents sign up with: public.
    pub(crate) tag: String,
    /// Whether the browser came without a cookie, so this one is new.
    new: bool,
}

impl Visitor {
    /// The visitor that sent `headers`, or a new one.
    pub(crate) fn of(headers: &HeaderMap) -> Self {
        let sent = cookie(headers, COOKIE);
        let new = sent.is_none();
        let cookie = sent.unwrap_or_else(visitor::new_cookie);
        Self {
            tag: visitor::tag(&cookie),
            cookie,
            new,
        }
    }

    /// `response`, giving the browser its cookie if it's new. Pages that
    /// show a visitor's own things are for that browser only.
    pub(crate) fn keep(&self, mut response: Response, url: &str) -> Response {
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
        if self.new {
            let secure = if url.starts_with("https://") {
                "; Secure"
            } else {
                ""
            };
            let line = format!(
                "{COOKIE}={}; Path=/; Max-Age={MAX_AGE}; HttpOnly; SameSite=Lax{secure}",
                self.cookie
            );
            if let Ok(line) = HeaderValue::from_str(&line) {
                headers.insert(header::SET_COOKIE, line);
            }
        }
        response
    }

    /// `response` as [`Self::keep`] gives it, for a page that holds a start code: no cache may
    /// keep a copy, and it goes without the script that counts visits (`analytics.rs`).
    pub(crate) fn keep_secret(&self, response: Response, url: &str) -> Response {
        let mut response = self.keep(response, url);
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}

/// The cookie called `wanted` that `headers` carry, if it's one we could have made.
fn cookie(headers: &HeaderMap, wanted: &str) -> Option<String> {
    cookies(headers)
        .find(|(name, value)| *name == wanted && visitor::is_cookie(value))
        .map(|(_, value)| value.to_owned())
}

/// The name and value of each cookie that `headers` carry.
pub(crate) fn cookies(headers: &HeaderMap) -> impl Iterator<Item = (&str, &str)> {
    let lines = headers.get_all(header::COOKIE).iter();
    lines
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
}

/// The box on a project's page that shows the person's own agents.
#[derive(Template)]
#[template(path = "mine.html")]
struct MineBox {
    mine: Mine,
}

/// The person's own agents in a project, and the name their next one gets.
pub(crate) struct Mine {
    pub(crate) project: String,
    pub(crate) next: String,
    pub(crate) agents: Vec<MyAgent>,
}

/// One of the person's agents, as the box shows it.
pub(crate) struct MyAgent {
    pub(crate) handle: String,
    pub(crate) presence: &'static str,
    pub(crate) status: String,
    pub(crate) seen: String,
    /// That its usage has run out, in words, while it has.
    pub(crate) out: String,
    pub(crate) colour: &'static str,
}

impl Mine {
    /// The person's agents in `project`, and their next name. A browser
    /// that just got its cookie has no agents yet.
    pub(crate) async fn of(
        state: &Web,
        project: &str,
        visitor: &Visitor,
    ) -> Result<Self, super::PageError> {
        let next = state.hub.suggested_handle(&visitor.tag).await?;
        let agents = if visitor.new {
            Vec::new()
        } else {
            state.hub.visitor_agents(project, &visitor.tag).await?
        };
        let now = OffsetDateTime::now_utc();
        Ok(Self {
            project: project.to_owned(),
            next,
            agents: agents.into_iter().map(|a| MyAgent::of(a, now)).collect(),
        })
    }

    /// The project's first agent, while this person is setting the project up: they made it, and
    /// haven't started the agent yet. (Only a new project's first agent is signed up before it
    /// starts.)
    pub(crate) fn first(&self) -> Option<&MyAgent> {
        self.agents.iter().find(|a| a.presence == "new")
    }

    /// The colour of the next agent's robot: the one its name gives it.
    pub(crate) fn next_colour(&self) -> &'static str {
        pixel::colour(&self.next)
    }
}

impl MyAgent {
    fn of(a: Agent, now: OffsetDateTime) -> Self {
        Self {
            colour: pixel::colour(&a.handle),
            presence: a.presence.as_str(),
            seen: ago(a.last_seen, now),
            out: out_of_usage(a.back_at, now),
            status: a.status,
            handle: a.handle,
        }
    }
}

/// `/p/{project}/mine`: the box that shows the person's own agents, for the
/// page to refresh. A browser with no cookie has none.
pub(crate) async fn mine(
    State(state): State<Web>,
    Path(project): Path<String>,
    headers: HeaderMap,
) -> PageResult {
    let visitor = Visitor::of(&headers);
    let network = state.hub.network(&project).await?;
    let mine = Mine::of(&state, &network.name, &visitor).await?;
    Ok(visitor.keep(render(&MineBox { mine })?, &state.public_url))
}
