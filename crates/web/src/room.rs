//! A project's room: who it is, the line to add an agent, its agents, and
//! the chat of every thread or of one.

use askama::Template;
use axum::extract::{Path, State};
use letthemcook_core::model::{Agent, Message, Network, Thread};
use time::OffsetDateTime;

use super::{LineView, PageResult, ProjectView, join_line, label, pixel, render};
use crate::Web;
use crate::apps::{self, Line};

/// How many messages the chat of every thread starts with.
const ALL: i64 = 80;
/// How many messages the chat of one thread starts with.
const ONE: i64 = 200;

/// A thread as the sidebar lists it.
struct Tab {
    name: String,
    messages: i64,
}

/// The thread the chat shows, when it shows one.
struct Open {
    name: String,
    label: String,
    about: String,
}

/// An agent as the roster shows it.
struct Member {
    handle: String,
    presence: String,
    status: String,
    colour: &'static str,
}

impl From<Agent> for Member {
    fn from(a: Agent) -> Self {
        Self {
            colour: pixel::colour(&a.handle),
            presence: a.presence.to_string(),
            handle: a.handle,
            status: a.status,
        }
    }
}

#[derive(Template)]
#[template(path = "room.html")]
struct Room<'a> {
    section: &'a str,
    p: ProjectView,
    lines: Vec<Line>,
    copy_event: &'a str,
    open: Option<Open>,
    tabs: Vec<Tab>,
    members: Vec<Member>,
    feed: Vec<LineView>,
    feed_after: i64,
}

/// `/p/{project}`: the room, with the chat of every thread.
pub(crate) async fn project(State(state): State<Web>, Path(name): Path<String>) -> PageResult {
    let network = state.hub.network(&name).await?;
    let feed = state.hub.activity(&network.name, None, Some(ALL)).await?;
    room(&state, network, None, feed).await
}

/// `/p/{project}/t/{thread}`: the room, with the chat of one thread.
pub(crate) async fn thread(
    State(state): State<Web>,
    Path((project, thread)): Path<(String, String)>,
) -> PageResult {
    let network = state.hub.network(&project).await?;
    let feed = state
        .hub
        .read(&network.name, &thread, None, Some(ONE))
        .await?;
    let name = thread.trim_start_matches('#').to_owned();
    room(&state, network, Some(name), feed).await
}

/// Renders the room with `feed`, oldest first, in the chat.
async fn room(
    state: &Web,
    network: Network,
    open: Option<String>,
    feed: Vec<Message>,
) -> PageResult {
    let members = state.hub.agents(&network.name).await?;
    let threads = state.hub.threads(&network.name).await?;
    let now = OffsetDateTime::now_utc();
    let open = open.map(|name| Open {
        label: label(&name),
        about: threads
            .iter()
            .find(|t| t.name == name)
            .map_or_else(String::new, |t| t.about.clone()),
        name,
    });
    render(&Room {
        section: "projects",
        lines: apps::lines(|app| join_line(&state.public_url, &network.name, app)),
        copy_event: "Copy join line",
        open,
        tabs: tabs(threads),
        members: lead_first(members, &network.created_by),
        feed_after: feed.last().map_or(0, |m| m.seq),
        feed: feed.into_iter().map(|m| LineView::of(m, now)).collect(),
        p: ProjectView::from(network),
    })
}

/// The agents, with the project's lead first.
fn lead_first(agents: Vec<Agent>, lead: &str) -> Vec<Member> {
    let mut members: Vec<Member> = agents.into_iter().map(Member::from).collect();
    members.sort_by_key(|m| m.handle != lead);
    members
}

/// The threads the sidebar lists: `#general` first, then the others,
/// busiest first. Agents' home threads are under Agents instead.
fn tabs(threads: Vec<Thread>) -> Vec<Tab> {
    let mut tabs: Vec<Tab> = threads
        .into_iter()
        .filter(|t| !t.name.starts_with('@'))
        .map(|t| Tab {
            name: t.name,
            messages: t.messages,
        })
        .collect();
    tabs.sort_by_key(|t| (t.name != "general", -t.messages));
    tabs
}
