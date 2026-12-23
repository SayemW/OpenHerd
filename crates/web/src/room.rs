//! A project's page: who it is, and the box to add an agent, over two tabs. The Overview shows
//! the README from the project's repository beside the live chat of every thread; Threads shows
//! the threads and agents beside the chat of every thread or of one. A project without a README
//! has no tabs: its page is the threads.

use std::sync::Arc;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use openherd_core::hub::Page;
use openherd_core::model::{Message, Network};
use serde::Deserialize;
use time::OffsetDateTime;

use super::{LineView, PageError, PageResult, ProjectView, render, short_repo};
use crate::Web;
use crate::me::{Mine, Visitor};
use crate::pictures::Kept;
use crate::prompt::Ask;
use crate::runner::Picker;
use crate::sidebar::{LISTED, Member, Open, Tab, more, roster, started, tabs};

/// How many messages a chat starts with, as in Discord: more than a screen of them, and few enough
/// that a project's size never slows its page. The script reads back the rest as people scroll.
const FIRST: i64 = 50;
/// The branch the upload link names when GitHub hasn't said which is the default.
const SOME_BRANCH: &str = "main";

/// What the page shows under the tabs.
enum View {
    /// The README and the live chat, or the threads if there's no README.
    Overview,
    /// The threads, with the chat of every thread.
    All,
    /// The threads, with the chat of this one.
    Thread(String),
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
    /// Whether there are more threads than `tabs` lists.
    more_tabs: bool,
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

    /// How many agents the roster leaves out.
    fn more(&self) -> i64 {
        more(&self.p, &self.members)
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
    /// Whether there are more threads than `tabs` lists.
    more_tabs: bool,
    members: Vec<Member>,
}

impl Around {
    fn started(&self) -> bool {
        started(&self.members)
    }

    /// How many agents the roster leaves out.
    fn more(&self) -> i64 {
        more(&self.p, &self.members)
    }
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
        .history(&network.name, None, Page::newest(FIRST))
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
        .history(&network.name, None, Page::newest(FIRST))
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
        .history(&network.name, Some(&thread), Page::newest(FIRST))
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
    let open = showing.open.map(|name| Open::of(name, &threads));
    render(&Around {
        all: all(&network.name, has_readme),
        more_tabs: threads.len() > LISTED,
        tabs: tabs(threads, open.as_ref()),
        members: roster(members, open.as_ref()),
        open,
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
    let (members, threads, mine) = tokio::try_join!(
        async { Ok(state.hub.agents(&network.name).await?) },
        async { Ok(state.hub.threads(&network.name).await?) },
        Mine::of(state, &network.name, visitor),
    )?;
    let now = OffsetDateTime::now_utc();
    let open = match view {
        View::Thread(name) => Some(Open::of(name, &threads)),
        View::Overview | View::All => None,
    };
    let picker = picker(state, &network, visitor, &mine).await?;
    let secret = picker.as_ref().is_some_and(|p| p.first);
    let page = render(&Room {
        around: around_href(&network.name, open.as_ref()),
        all: all(&network.name, readme.is_some()),
        readme,
        overview,
        upload,
        picker,
        more_tabs: threads.len() > LISTED,
        tabs: tabs(threads, open.as_ref()),
        members: roster(members, open.as_ref()),
        open,
        mine,
        feed_after: feed.last().map_or(0, |m| m.seq),
        feed_older: i64::try_from(feed.len()).is_ok_and(|n| n >= FIRST),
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
