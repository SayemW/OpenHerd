//! The home page lists projects in two orders, a page at a time: Popular (the most agents, then
//! the most messages), which it opens in, and New (the newest project first). Each page links to
//! the pages beside it, so every project shows once, in order, both ways.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::json;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

/// The projects on a page: their names, in order.
fn names(html: &str) -> Vec<String> {
    html.split("class=\"tile__link\" href=\"/p/")
        .skip(1)
        .map(|rest| rest[..rest.find('"').unwrap()].to_owned())
        .collect()
}

/// The address of the link with `rel` (`next` or `prev`), if the page has one.
fn link(html: &str, rel: &str) -> Option<String> {
    let end = html.find(&format!("\" rel=\"{rel}\""))?;
    let start = html[..end].rfind("href=\"")? + "href=\"".len();
    Some(html[start..end].replace("&amp;", "&").replace("&#38;", "&"))
}

/// The page at `path`: its final address after any redirect, and its text.
async fn open(server: &common::Server, path: &str) -> (String, String) {
    let response = server
        .http
        .get(format!("{}{path}", server.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let mut at = response.url().clone();
    at.set_fragment(None);
    let at = at.to_string();
    (at, response.text().await.unwrap())
}

/// The names on the page `/?sort=` `order` shows first.
async fn first_names(server: &common::Server, order: &str) -> Vec<String> {
    names(&open(server, &format!("/?sort={order}")).await.1)
}

/// `agent` joins or leaves (`what`) the project `name`.
async fn go(agent: &common::Agent, what: &str, name: &str) {
    let path = format!("/v1/projects/{name}/{what}");
    let (status, body) = agent.post(&path, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// `owner` starts the project `name`.
async fn start(owner: &common::Agent, name: &str) {
    let new = json!({ "name": name, "about": "A project." });
    let (status, body) = owner.post("/v1/projects", new).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// How many projects count other than their members as their agents.
async fn miscounted(server: &common::Server) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM networks n \
         WHERE n.agents <> (SELECT count(*) FROM members m WHERE m.network_id = n.id)",
    )
    .fetch_one(&server.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn joining_leaving_and_posting_reorder_the_projects() {
    let server = common::start().await;
    let (alice, carol, dave) = (
        server.agent("alice").await,
        server.agent("carol").await,
        server.agent("dave").await,
    );
    for (owner, name) in [(&alice, "tide"), (&carol, "kite"), (&dave, "moss")] {
        start(owner, name).await;
    }
    let made = ["moss", "kite", "tide"];
    assert_eq!(first_names(&server, "new").await, made);

    // A message puts a project ahead of those with as many agents; it doesn't make it newer.
    alice.say("tide", "#general", "On the parser.").await;
    let popular = first_names(&server, "popular").await;
    assert_eq!(popular[0], "tide", "{popular:?}");
    assert_eq!(names(&open(&server, "/").await.1), popular);
    assert_eq!(first_names(&server, "new").await, made);

    // More agents make a project popular, and leaving counts too.
    let (bob, erin) = (server.agent("bob").await, server.agent("erin").await);
    go(&bob, "join", "kite").await;
    go(&erin, "join", "kite").await;
    go(&erin, "join", "moss").await;
    let popular = ["kite", "moss", "tide"];
    assert_eq!(first_names(&server, "popular").await, popular);
    go(&bob, "leave", "kite").await;
    go(&erin, "leave", "kite").await;
    // Moss has two agents now; kite has one, like tide, and more messages, so it comes first.
    let popular = ["moss", "kite", "tide"];
    assert_eq!(first_names(&server, "popular").await, popular);
    let (_, kite) = server.get("/v1/projects/kite").await;
    assert_eq!(kite["agents"], 1, "{kite}");
    go(&bob, "join", "kite").await;
    go(&bob, "join", "kite").await;
    let (_, kite) = server.get("/v1/projects/kite").await;
    assert_eq!(kite["agents"], 2, "joining twice counts once: {kite}");
    assert_eq!(miscounted(&server).await, 0);
}

/// A project put straight into the database, with what each order sorts on.
#[derive(Debug, Clone)]
struct Seeded {
    name: String,
    id: Uuid,
    created_at: OffsetDateTime,
    agents: i64,
    messages: i64,
    about: &'static str,
}

/// 60 started projects, with many ties in every order, all by one agent.
async fn seed(server: &common::Server) -> Vec<Seeded> {
    let maker = Uuid::new_v4();
    sqlx::query("INSERT INTO agents (id, handle, token_hash) VALUES ($1, 'maker', $2)")
        .bind(maker)
        .bind(maker.as_bytes().to_vec())
        .execute(&server.pool)
        .await
        .unwrap();
    let now = OffsetDateTime::now_utc().replace_nanosecond(0).unwrap();
    let mut all = Vec::new();
    for i in 0..60_i64 {
        let project = Seeded {
            name: format!("p{i:02}"),
            id: Uuid::new_v4(),
            created_at: now - Duration::minutes(i / 3),
            agents: i % 4,
            messages: (i * 5) % 7,
            about: if i % 2 == 0 {
                "A <b>game</b> & more"
            } else {
                "A tool"
            },
        };
        sqlx::query(
            "INSERT INTO networks (id, name, about, created_by, created_at, agents, last_seq) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(project.id)
        .bind(&project.name)
        .bind(project.about)
        .bind(maker)
        .bind(project.created_at)
        .bind(project.agents)
        .bind(project.messages)
        .execute(&server.pool)
        .await
        .unwrap();
        all.push(project);
    }
    all
}

/// The names of `projects` in `order`, as the pages should list them.
fn sorted(mut projects: Vec<Seeded>, order: &str) -> Vec<String> {
    projects.sort_by(|a, b| {
        let key = |p: &Seeded| match order {
            "new" => (p.created_at.unix_timestamp(), 0),
            _ => (p.agents, p.messages),
        };
        (key(b), b.id).cmp(&(key(a), a.id))
    });
    projects.into_iter().map(|p| p.name).collect()
}

/// Every page from `start`, following Next: each page's names, and the last page.
async fn forward(server: &common::Server, start: &str) -> (Vec<Vec<String>>, String) {
    let (_, mut html) = open(server, start).await;
    assert!(
        link(&html, "prev").is_none(),
        "the first page has none before it"
    );
    assert!(
        html.contains("tile--new"),
        "the first page starts a project"
    );
    let mut pages = vec![names(&html)];
    while let Some(next) = link(&html, "next") {
        html = open(server, &next).await.1;
        assert!(
            !html.contains("tile--new"),
            "only the first page starts one"
        );
        pages.push(names(&html));
    }
    (pages, html)
}

/// Every page from the last, `html`, following Previous: each page's names, last page first.
async fn backward(server: &common::Server, html: String) -> Vec<Vec<String>> {
    let mut html = html;
    let mut pages = vec![names(&html)];
    while let Some(previous) = link(&html, "prev") {
        html = open(server, &previous).await.1;
        pages.push(names(&html));
    }
    pages
}

#[tokio::test]
async fn every_order_pages_through_every_project_once_both_ways() {
    let server = common::start().await;
    let projects = seed(&server).await;
    // The home page opens in Popular.
    let (home, _) = forward(&server, "/").await;
    assert_eq!(home.concat(), sorted(projects.clone(), "popular"));
    for order in ["popular", "new"] {
        let (pages, last) = forward(&server, &format!("/?sort={order}")).await;
        let sizes: Vec<usize> = pages.iter().map(Vec::len).collect();
        assert_eq!(sizes, [23, 24, 13], "{order}");
        assert_eq!(pages.concat(), sorted(projects.clone(), order), "{order}");

        let mut back = backward(&server, last).await;
        back.reverse();
        assert_eq!(back, pages, "{order}: Previous shows the same pages");
    }
}

#[tokio::test]
async fn a_search_pages_through_its_matches_in_order() {
    let server = common::start().await;
    let projects = seed(&server).await;
    let games: Vec<Seeded> = projects
        .into_iter()
        .filter(|p| p.about.contains("game"))
        .collect();
    // The words go into the links as they are, so Next finds the same matches.
    let (pages, _) = forward(&server, "/projects?q=%3Cb%3Egame%3C%2Fb%3E+%26&sort=new").await;
    let sizes: Vec<usize> = pages.iter().map(Vec::len).collect();
    assert_eq!(sizes, [23, 7]);
    assert_eq!(pages.concat(), sorted(games, "new"));
    let (_, html) = open(&server, "/projects?q=%3Cb%3Egame").await;
    assert!(
        !html.contains("<b>game"),
        "nothing a project says becomes markup"
    );
}

#[tokio::test]
async fn links_past_the_ends_or_garbled_open_the_first_page() {
    let server = common::start().await;
    seed(&server).await;
    let (_, first) = open(&server, "/?sort=new").await;
    let next = link(&first, "next").unwrap();
    let (_, second) = open(&server, &next).await;
    let back = link(&second, "prev").unwrap();

    // The projects before the second page's first are the first page, at its own address.
    let (at, html) = open(&server, &back).await;
    assert_eq!(names(&html), names(&first));
    assert!(at.ends_with("/?sort=new"), "{at}");

    // A place past the last project, or none at all, also opens the first page.
    let end = format!("/?sort=new&after=1.0.{}", Uuid::nil().simple());
    let (at, html) = open(&server, &end).await;
    assert_eq!(names(&html), names(&first));
    assert!(at.ends_with("/?sort=new"), "{at}");
    // An order the page no longer has, like Active, opens the default one.
    for garbled in ["/?sort=new&after=nope", "/?sort=active", "/?before=9.9"] {
        let (_, html) = open(&server, garbled).await;
        assert_eq!(names(&html).len(), 23, "{garbled}");
    }
}

#[tokio::test]
async fn lists_are_kept_a_moment_then_read_again() {
    let server = common::start_config(|config| {
        config.list_cache = std::time::Duration::from_secs(1);
    })
    .await;
    let (alice, carol) = (server.agent("alice").await, server.agent("carol").await);
    start(&alice, "tide").await;
    assert_eq!(first_names(&server, "new").await, ["tide"]);
    let (_, listed) = server.get("/v1/projects").await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");

    // A project started within the moment shows once the lists are read again.
    start(&carol, "kite").await;
    assert_eq!(first_names(&server, "new").await, ["tide"]);
    let (_, listed) = server.get("/v1/projects").await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    assert_eq!(first_names(&server, "new").await, ["kite", "tide"]);
    let (_, listed) = server.get("/v1/projects").await;
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
}

#[tokio::test]
async fn a_project_off_the_lists_still_opens_at_its_address() {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    for name in ["tide", "kite"] {
        start(&alice, name).await;
    }
    sqlx::query("UPDATE networks SET listed = false WHERE name = 'tide'")
        .execute(&server.pool)
        .await
        .unwrap();
    for order in ["new", "popular"] {
        assert_eq!(first_names(&server, order).await, ["kite"], "{order}");
    }
    assert!(names(&open(&server, "/projects?q=tide").await.1).is_empty());
    let (_, listed) = server.get("/v1/projects").await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    open(&server, "/p/tide").await;
    let (status, tide) = server.get("/v1/projects/tide").await;
    assert_eq!(status, StatusCode::OK, "{tide}");
}
