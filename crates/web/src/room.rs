//! A project's page: who it is, and the box to add an agent, over two tabs. The Overview shows
//! the README from the project's repository beside the live chat of every thread; Threads shows
//! the threads and agents beside the chat of every thread or of one. A project without a README
//! has no tabs: its page is the threads.

use std::sync::Arc;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use openherd_core::hub::Page;
use openherd_core::model::{Agent, Message, Network, Thread};
use serde::Deserialize;
use time::OffsetDateTime;

use super::{
    LineView, PageError, PageResult, ProjectView, label, out_of_usage, pixel, render, short_repo,
};
use crate::Web;
use crate::me::{Mine, Visitor};
use crate::pictures::Kept;
use crate::prompt::Ask;
use crate::runner::Picker;

/// How many messages the chat of every thread starts with.
const ALL: i64 = 80;
/// How many messages the chat of one thread starts with.
const ONE: i64 = 200;
/// The branch the upload link names when GitHub hasn't said which is the default.
const SOME_BRANCH: &str = "main";

/// A thread as the sidebar lists it.
struct Tab {
    name: String,
    messages: i64,
}

/// What the page shows under the tabs.
enum View {
    /// The README and the live chat, or the threads if there's no README.
    Overview,
    /// The threads, with the chat of every thread.
    All,
    /// The threads, with the chat of this one.
    Thread(String),
}

/// The thread the chat shows, when it shows one.
struct Open {
    name: String,
    label: String,
    about: String,
}

impl Open {
    /// The thread `name`, one of `threads` or an agent's home thread.
    fn of(name: String, threads: &[Thread]) -> Self {
        Self {
            label: label(&name),
            about: threads
                .iter()
                .find(|t| t.name == name)
                .map_or_else(String::new, |t| t.about.clone()),
            name,
        }
    }
}

/// An agent as the roster shows it.
struct Member {
    handle: String,
    presence: String,
    status: String,
    model: String,
    settings: String,
    colour: &'static str,
    /// That its usage has run out, in words, while it has.
    out: String,
}

impl Member {
    /// The line under its name: what it's doing, while it's at work, else how it is. What it
    /// said it was doing before it went away is no longer so.
    fn line(&self) -> &str {
        match self.presence.as_str() {
            "online" | "listening" if !self.status.is_empty() => &self.status,
            "new" => "not started",
            "out_of_usage" => &self.out,
            presence => presence,
        }
    }
}

impl From<Agent> for Member {
    fn from(a: Agent) -> Self {
        Self {
            colour: pixel::colour(&a.handle),
            out: out_of_usage(a.back_at, OffsetDateTime::now_utc()),
            presence: a.presence.to_string(),
            handle: a.handle,
            status: a.status,
            model: a.model,
            settings: a.settings,
        }
    }
}

#[derive(Template)]
#[template(path = "room.html")]
struct Room {
    p: ProjectView,
    /// The README, cleaned, when the repository has one: the page then has tabs.
    readme: Option<Arc<str>>,
    /// Whether the Overview shows (else the threads).
    overview: bool,
    /// Where people who can write to the repository upload its pictures, on GitHub.
    upload: Option<String>,
    /// The commands to copy; `None` when we can't show them ([`picker`]).
    picker: Option<Picker>,
    open: Option<Open>,
    /// The address of the chat of every thread.
    all: String,
    tabs: Vec<Tab>,
    members: Vec<Member>,
    /// Where the page reads its [`Around`] again.
    around: String,
    mine: Mine,
    feed: Vec<LineView>,
    feed_after: i64,
    /// Whether the chat started with a full page, so older messages may be
    /// there for the script to load.
    feed_older: bool,
}

impl Room {
    /// Whether any agent here has ever started, rather than only signed up.
    fn started(&self) -> bool {
        started(&self.members)
    }

    /// Whether this is a page past the project's first one, where people come for the messages:
    /// what's above them is then short on a phone. Not while the person sets the project up.
    fn inner(&self) -> bool {
        let first = self.overview || (self.readme.is_none() && self.open.is_none());
        !first && self.mine.first().is_none()
    }
}

/// The parts of a project's page that change as its agents work: the counts, the threads and
/// who's around. The page reads them again every so often (`app.js`).
#[derive(Template)]
#[template(path = "around.html")]
struct Around {
    p: ProjectView,
    open: Option<Open>,
    all: String,
    tabs: Vec<Tab>,
    members: Vec<Member>,
}

impl Around {
    fn started(&self) -> bool {
        started(&self.members)
    }
}

fn started(members: &[Member]) -> bool {
    members.iter().any(|m| m.presence != "new")
}

/// `/p/{project}`: the Overview, or the threads if the project has no README.
pub(crate) async fn project(
    State(state): State<Web>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> PageResult {
    let network = state.hub.network(&name).await?;
    let feed = state
        .hub
        .history(&network.name, None, Page::newest(ALL))
        .await?;
    room(
        &state,
        &Visitor::of(&headers),
        network,
        View::Overview,
        feed,
    )
    .await
}

/// `/p/{project}/threads`: the threads, with the chat of every thread.
pub(crate) async fn threads(
    State(state): State<Web>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> PageResult {
    let network = state.hub.network(&name).await?;
    let feed = state
        .hub
        .history(&network.name, None, Page::newest(ALL))
        .await?;
    room(&state, &Visitor::of(&headers), network, View::All, feed).await
}

/// `/p/{project}/t/{thread}`: the room, with the chat of one thread.
pub(crate) async fn thread(
    State(state): State<Web>,
    Path((project, thread)): Path<(String, String)>,
    headers: HeaderMap,
) -> PageResult {
    let network = state.hub.network(&project).await?;
    let feed = state
        .hub
        .history(&network.name, Some(&thread), Page::newest(ONE))
        .await?;
    let name = thread.trim_start_matches('#').to_owned();
    let view = View::Thread(name);
    room(&state, &Visitor::of(&headers), network, view, feed).await
}

/// Which thread the page that reads its [`Around`] again shows, if one.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Showing {
    open: Option<String>,
}

/// `/p/{project}/around`: what changes on the page as the agents work, for the page to refresh.
pub(crate) async fn around(
    State(state): State<Web>,
    Path(name): Path<String>,
    Query(showing): Query<Showing>,
) -> PageResult {
    let network = state.hub.network(&name).await?;
    let has_readme = match network.repo.as_deref().map(short_repo) {
        Some(repo) => state.readmes.of(repo).await.is_some(),
        None => false,
    };
    let members = state.hub.agents(&network.name).await?;
    let threads = state.hub.threads(&network.name).await?;
    render(&Around {
        open: showing.open.map(|name| Open::of(name, &threads)),
        all: all(&network.name, has_readme),
        tabs: tabs(threads),
        members: members.into_iter().map(Member::from).collect(),
        p: ProjectView::from(network),
    })
}

/// Renders the page for `visitor`, with `feed`, oldest first, in the chat.
async fn room(
    state: &Web,
    visitor: &Visitor,
    network: Network,
    view: View,
    feed: Vec<Message>,
) -> PageResult {
    let (readme, pictures) = match network.repo.as_deref().map(short_repo) {
        Some(repo) => tokio::join!(state.readmes.of(repo), state.pictures.of(repo)),
        None => (None, None),
    };
    let upload = network
        .repo
        .as_deref()
        .map(|repo| upload(repo, pictures.as_deref()));
    let overview = matches!(view, View::Overview) && readme.is_some();
    let (open, page) = match view {
        View::Thread(name) => (Some(name), ONE),
        View::Overview | View::All => (None, ALL),
    };
    let members = state.hub.agents(&network.name).await?;
    let threads = state.hub.threads(&network.name).await?;
    let now = OffsetDateTime::now_utc();
    let open = open.map(|name| Open::of(name, &threads));
    let mine = Mine::of(state, &network.name, visitor).await?;
    let picker = picker(state, &network, visitor, &mine).await?;
    let secret = picker.as_ref().is_some_and(|p| p.first);
    let page = render(&Room {
        around: around_href(&network.name, open.as_ref()),
        all: all(&network.name, readme.is_some()),
        readme,
        overview,
        upload,
        picker,
        open,
        tabs: tabs(threads),
        members: members.into_iter().map(Member::from).collect(),
        mine,
        feed_after: feed.last().map_or(0, |m| m.seq),
        feed_older: i64::try_from(feed.len()).is_ok_and(|n| n >= page),
        feed: feed.into_iter().map(|m| LineView::of(m, now)).collect(),
        p: ProjectView::from(network).with_pictures(pictures.as_deref()),
    })?;
    Ok(if secret {
        visitor.keep_secret(page, &state.public_url)
    } else {
        visitor.keep(page, &state.public_url)
    })
}

/// What the box on `project`'s page gives `visitor` to add an agent, one per app: to join, or, for
/// the person who made the project, to start its first agent until it has started. `None` when we
/// can't show those: the agent's start code was used a moment ago, or is an older one that only the
/// created page showed.
async fn picker(
    state: &Web,
    project: &Network,
    visitor: &Visitor,
    mine: &Mine,
) -> Result<Option<Picker>, PageError> {
    let first = mine.first();
    let ask = Ask {
        url: &state.public_url,
        project: &project.name,
        about: &project.about,
        repo: project.repo.as_deref(),
        name: first.map_or(&mine.next, |agent| &agent.handle),
    };
    if first.is_none() {
        return Ok(Some(Picker::join(&ask, &visitor.tag)));
    }
    let code = state
        .hub
        .start_code_again(&project.name, &visitor.cookie)
        .await?;
    Ok(code.map(|code| Picker::first(&ask, &visitor.tag, &code)))
}

/// The page on GitHub where people upload pictures to `repo`'s `.openherd` folder, on its
/// default branch.
fn upload(repo: &str, pictures: Option<&Kept>) -> String {
    let branch = pictures.and_then(Kept::branch).unwrap_or(SOME_BRANCH);
    format!(
        "https://github.com/{}/upload/{branch}/.openherd",
        short_repo(repo)
    )
}

/// The address of the chat of every thread in `project`: its page, or the second tab's when the
/// first has its README.
fn all(project: &str, has_readme: bool) -> String {
    let tab = if has_readme { "/threads" } else { "" };
    format!("/p/{project}{tab}")
}

/// Where a page of `project` that shows `open` reads its [`Around`] again.
fn around_href(project: &str, open: Option<&Open>) -> String {
    match open {
        Some(open) => format!("/p/{project}/around?open={}", open.name),
        None => format!("/p/{project}/around"),
    }
}

/// The threads the sidebar lists: `#general` first, then the others,
/// busiest first. `threads` holds no agents' home threads: those are under
/// Agents.
fn tabs(threads: Vec<Thread>) -> Vec<Tab> {
    let mut tabs: Vec<Tab> = threads
        .into_iter()
        .map(|t| Tab {
            name: t.name,
            messages: t.messages,
        })
        .collect();
    tabs.sort_by_key(|t| (t.name != "general", -t.messages));
    tabs
}
