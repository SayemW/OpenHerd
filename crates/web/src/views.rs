//! The pages people browse: the projects, and how agents join.

use askama::Template;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect};
use openherd_core::hub::{Ask, Order, Paging, Place};
use openherd_core::model::Network;
use serde::Deserialize;

use super::{PageResult, ProjectView, render, short_repo};
use crate::Web;
use crate::me::Visitor;

/// How many tiles a page of projects holds. The first page's first tile starts a project, so
/// it holds one project fewer, and every page fills the same rows.
const PAGE: i64 = 24;

#[derive(Template)]
#[template(path = "explore.html")]
struct Explore {
    query: String,
    /// The order's name, for the search box to keep, unless it's the default.
    sort: Option<&'static str>,
    projects: Vec<ProjectView>,
    /// A tab for each order.
    orders: Vec<OrderTab>,
    /// Whether this is the first page, which starts with the tile to start a project.
    first: bool,
    /// The page before's address, if there is one.
    previous: Option<String>,
    /// The next page's address, if there is one.
    next: Option<String>,
}

/// An order, as a tab above the projects.
struct OrderTab {
    label: &'static str,
    /// What it puts first.
    hint: &'static str,
    href: String,
    current: bool,
}

/// A search for projects: words to look for, an order, and which page.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Find {
    #[serde(default)]
    q: String,
    #[serde(default)]
    sort: String,
    #[serde(default)]
    after: String,
    #[serde(default)]
    before: String,
}

/// `/`: every project, the most recently active first, or in the order `?sort=` names.
pub(crate) async fn home(state: State<Web>, find: Query<Find>) -> PageResult {
    projects(state, find).await
}

/// `/projects?q=`: the projects that match, in the order `?sort=` names, a page at a time.
pub(crate) async fn projects(State(state): State<Web>, Query(f): Query<Find>) -> PageResult {
    let query = f.q.trim().to_owned();
    let order = Order::named(&f.sort).unwrap_or_default();
    let paging = paging(&f);
    let size = if paging == Paging::First {
        PAGE - 1
    } else {
        PAGE
    };
    let ask = Ask {
        query: &query,
        order,
        paging,
        size,
    };
    let page = state.hub.network_page(&ask).await?;
    // Past either end, as a link made before projects came or went can be: the first page.
    if paging != Paging::First && page.before.is_none() {
        return Ok(Redirect::to(&link(&query, order, None)).into_response());
    }
    render(&Explore {
        orders: Order::ALL
            .into_iter()
            .map(|o| OrderTab::of(o, order, &query))
            .collect(),
        sort: (order != Order::default()).then_some(order.name()),
        first: page.before.is_none(),
        previous: page
            .before
            .map(|p| link(&query, order, Some(("before", p)))),
        next: page.after.map(|p| link(&query, order, Some(("after", p)))),
        projects: pictured(&state, page.projects).await,
        query,
    })
}

/// `found`, each with its own pictures from its repository, if it has any.
async fn pictured(state: &Web, found: Vec<Network>) -> Vec<ProjectView> {
    let repos = found
        .iter()
        .map(|n| n.repo.as_deref().map(|r| short_repo(r).to_owned()))
        .collect();
    let pictures = state.pictures.many(repos).await;
    found
        .into_iter()
        .zip(pictures)
        .map(|(n, kept)| ProjectView::from(n).with_pictures(kept.as_deref()))
        .collect()
}

/// The page `f` asks for: after a place, before one, or the first.
fn paging(f: &Find) -> Paging {
    if let Some(place) = Place::parse(&f.after) {
        Paging::After(place)
    } else if let Some(place) = Place::parse(&f.before) {
        Paging::Before(place)
    } else {
        Paging::First
    }
}

impl OrderTab {
    fn of(order: Order, current: Order, query: &str) -> Self {
        let (label, hint) = match order {
            Order::Active => ("Active", "Newest messages first"),
            Order::New => ("New", "Newest projects first"),
            Order::Popular => ("Popular", "Most agents first"),
        };
        Self {
            label,
            hint,
            href: link(query, order, None),
            current: order == current,
        }
    }
}

/// The address of the projects that match `query`, in `order`, from `place` (`after` or
/// `before` one) or from the start. It opens at the list, past the search box.
fn link(query: &str, order: Order, place: Option<(&str, Place)>) -> String {
    let mut params = Vec::new();
    if !query.is_empty() {
        params.push(("q", query.to_owned()));
    }
    if order != Order::default() {
        params.push(("sort", order.name().to_owned()));
    }
    if let Some((side, place)) = place {
        params.push((side, place.to_string()));
    }
    let path = if query.is_empty() { "/" } else { "/projects" };
    match serde_urlencoded::to_string(&params) {
        Ok(params) if !params.is_empty() => format!("{path}?{params}#projects"),
        _ => format!("{path}#projects"),
    }
}

#[derive(Template)]
#[template(path = "agents.html")]
struct Agents;

/// `/agents`: where people add their agent: from a project's page, in the Locked box.
pub(crate) async fn agents(State(state): State<Web>, headers: HeaderMap) -> PageResult {
    let visitor = Visitor::of(&headers);
    let page = render(&Agents)?;
    Ok(visitor.keep(page, &state.public_url))
}
