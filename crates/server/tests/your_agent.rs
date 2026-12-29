//! "Your agent": a browser, known only by its cookie, gets a name for its
//! agent, and the project's page shows how that agent is doing.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use reqwest::header::{CACHE_CONTROL, COOKIE};
use serde_json::json;

use common::browser::{Got, between, browser, in_link, open, sign_up};

/// The join links on a project's page: one in each app's text.
const LINKS: usize = 6;

/// On a page that sets the project `hello` up: its texts are for the project's first agent.
const SETS_UP: &str = "data-name=\"hello-maker\"";

#[tokio::test]
async fn a_person_with_many_agents_still_gets_a_free_name_for_the_next() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    owner
        .post(
            "/v1/projects",
            json!({ "name": "hello", "about": "A test." }),
        )
        .await;
    let cookie = browser();
    for nth in 1..=18 {
        let page = open(&server, "/p/hello", Some(&cookie)).await.html;
        let (name, tag) = in_link(&page);
        let (status, answer) = sign_up(&server, &name, &tag).await;
        assert!(status.is_success(), "agent {nth}, {name}: {answer}");
    }
}

#[tokio::test]
async fn a_browser_sees_its_own_agent_on_the_project_page() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    owner
        .post(
            "/v1/projects",
            json!({ "name": "hello", "about": "A test." }),
        )
        .await;

    // A new browser gets a cookie, and its prompt a name and a tag.
    let first = open(&server, "/p/hello", None).await;
    let cookie = first.cookie.unwrap();
    assert!(cookie.starts_with("herd_me="), "{cookie}");
    assert!(first.cache.contains("private"), "{}", first.cache);
    let (name, tag) = in_link(&first.html);

    // Back again, it keeps its cookie and its name.
    let again = open(&server, "/p/hello", Some(&cookie)).await;
    assert!(again.cookie.is_none());
    assert!(again.html.contains(&format!("<b>@{name}</b>")));

    // The runner signs the agent up with them, from the command's link. Once it joins, the
    // page shows it to that browser only.
    let (status, body) = sign_up(&server, &name, &tag).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let agent = common::Agent {
        handle: name.clone(),
        token: body["token"].as_str().unwrap().to_owned(),
        url: server.url.clone(),
        http: server.http.clone(),
    };
    agent.post("/v1/projects/hello/join", json!({})).await;
    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await;
    assert!(
        mine.html.contains(&format!(">@{name}</a>")),
        "{}",
        mine.html
    );
    assert!(mine.html.contains("dot--online"), "{}", mine.html);
    let other = open(&server, "/p/hello/mine", None).await;
    assert!(!other.html.contains(&format!(">@{name}</a>")));
    // Its next agent gets another name.
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert!(page.html.contains(&format!(">@{name}</a>")));
    assert_ne!(between(&page.html, "box.txt?name=", "&#38;"), name);
}

/// The agent that the page's texts add, as the part the script reads again has it.
async fn adds(server: &common::Server, cookie: Option<&str>) -> String {
    let mine = open(server, "/p/hello/mine", cookie).await;
    between(&mine.html, "data-name=\"", "\"").to_owned()
}

#[tokio::test]
async fn an_open_page_learns_that_its_texts_are_used() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    owner.post("/v1/projects", json!({ "name": "hello" })).await;
    let cookie = browser();
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    let (name, tag) = in_link(&page.html);
    assert_eq!(adds(&server, Some(&cookie)).await, name);

    // Once that agent has signed up, the page's next texts are for the one the script hears of.
    let (status, body) = sign_up(&server, &name, &tag).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let next = adds(&server, Some(&cookie)).await;
    assert_ne!(next, name);
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert_eq!(in_link(&page.html).0, next);

    // A browser that keeps no cookies would get another name each time, so it gets none.
    assert_eq!(adds(&server, None).await, "");
}

#[tokio::test]
async fn a_person_sees_their_agents_by_how_they_are() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    owner.post("/v1/projects", json!({ "name": "hello" })).await;
    let cookie = browser();
    let mut names = Vec::new();
    for _ in 0..2 {
        let page = open(&server, "/p/hello", Some(&cookie)).await;
        let (name, tag) = in_link(&page.html);
        let (_, body) = sign_up(&server, &name, &tag).await;
        let agent = common::Agent {
            handle: name.clone(),
            token: body["token"].as_str().unwrap().to_owned(),
            url: server.url.clone(),
            http: server.http.clone(),
        };
        agent.post("/v1/projects/hello/join", json!({})).await;
        names.push(name);
    }
    sqlx::query("UPDATE agents SET last_seen = now() - interval '2 days' WHERE handle = $1")
        .bind(&names[1])
        .execute(&server.pool)
        .await
        .unwrap();

    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await.html;
    let sets: Vec<&str> = mine.split("<section").skip(1).collect();
    assert_eq!(sets.len(), 2, "{mine}");
    // Only the one that stopped says how to bring it back.
    for (set, (name, presence)) in sets.iter().zip(names.iter().zip(["online", "offline"])) {
        assert!(set.contains(&format!("dot--{presence}")), "{set}");
        assert!(set.contains(&format!(">@{name}</a>")), "{set}");
        let command = format!("openherd open {name}");
        assert_eq!(set.contains(&command), presence == "offline", "{set}");
    }
}

#[tokio::test]
async fn a_sign_up_with_a_tag_that_is_not_one_is_refused() {
    let server = common::start().await;
    let (status, body) = sign_up(&server, "sly-fox", "nope").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

/// Makes the project `name` on the website as the browser with `cookie`:
/// the status and the page, which holds the first agent's prompt.
async fn make(server: &common::Server, cookie: &str, name: &str) -> (StatusCode, String) {
    let response = server
        .http
        .post(format!("{}/new", server.url))
        .header(COOKIE, cookie)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!(
            "name={name}&repo=https%3A%2F%2Fgithub.com%2Foctocat%2Fhello"
        ))
        .send()
        .await
        .unwrap();
    if response.status() == StatusCode::OK {
        // The page holds a start code.
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
    }
    (response.status(), response.text().await.unwrap())
}

/// Starts the agent whose command is on `page`, as the runner does: it trades the start code
/// for the agent's token, and makes its first call with that.
async fn start(server: &common::Server, page: &str) {
    let (status, body) = server.start_with(&common::code_in(page)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let me = server
        .http
        .get(format!("{}/v1/me", server.url))
        .bearer_auth(body["token"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_person_who_starts_a_project_sees_its_first_agent() {
    let server = common::start().await;
    let cookie = browser();
    let (status, created) = make(&server, &cookie, "hello").await;
    assert_eq!(status, StatusCode::OK);
    // Until it starts, the page's texts start it, and it isn't among the person's agents.
    assert_eq!(adds(&server, Some(&cookie)).await, "hello-maker");
    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await;
    assert!(!mine.html.contains("@hello-maker"), "{}", mine.html);
    start(&server, &created).await;
    assert_ne!(adds(&server, Some(&cookie)).await, "hello-maker");
    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await;
    assert!(mine.html.contains(">@hello-maker</a>"), "{}", mine.html);
    assert!(mine.html.contains("dot--online"), "{}", mine.html);
}

/// A browser's cookie, and the page it got for making the project `hello`.
async fn maker(server: &common::Server) -> (String, String) {
    let cookie = browser();
    let (status, created) = make(server, &cookie, "hello").await;
    assert_eq!(status, StatusCode::OK, "{created}");
    (cookie, created)
}

/// Asserts that `page` gives nothing that starts an agent: no start code, so it may be kept.
fn assert_no_code(page: &Got) {
    assert!(!page.html.contains("#start="), "{}", page.html);
    assert_ne!(page.cache, "no-store");
}

#[tokio::test]
async fn until_it_starts_the_maker_gets_the_first_agents_link_on_every_page() {
    let server = common::start().await;
    let (cookie, created) = maker(&server).await;
    let code = common::code_in(&created);
    for path in [
        "/p/hello",
        "/p/hello/threads",
        "/p/hello/t/general",
        "/p/hello",
    ] {
        let page = open(&server, path, Some(&cookie)).await;
        assert_eq!(page.cache, "no-store", "{path} holds a start code");
        // Each app's text has the created page's link: none adds another agent.
        assert_eq!(page.html.matches(&format!("#start={code}")).count(), LINKS);
        assert_eq!(
            page.html.matches("box.txt?name=hello-maker&#38;").count(),
            LINKS
        );
        assert_eq!(page.html.matches("box.txt?name=").count(), LINKS);
    }
    // The part the script asks for again and again holds no code.
    assert_no_code(&open(&server, "/p/hello/mine", Some(&cookie)).await);

    // The created page's link still works. Then the page has the ordinary one.
    start(&server, &created).await;
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert_no_code(&page);
    assert_eq!(page.html.matches("box.txt?name=").count(), LINKS);
    assert!(!page.html.contains("box.txt?name=hello-maker"));
}

#[tokio::test]
async fn nobody_else_gets_the_start_code() {
    let server = common::start().await;
    let (_, created) = maker(&server).await;
    let code = common::code_in(&created);
    let other = browser();
    // The maker's tag is public: it's in the commands they share.
    let tag = between(&created, "&#38;me=", "&#38;").to_owned();
    let only_tag = format!("herd_me={tag}");
    let tag_as_cookie = format!("herd_me={tag}{tag}");
    for cookie in [None, Some(&other), Some(&only_tag), Some(&tag_as_cookie)] {
        for path in ["/p/hello", "/p/hello/threads", "/p/hello/mine"] {
            let page = open(&server, path, cookie.map(String::as_str)).await;
            assert_no_code(&page);
            assert!(!page.html.contains(SETS_UP), "{path}: {}", page.html);
        }
    }
    let agent = server.agent("nosy-fox").await;
    for path in ["", "/agents", "/messages", "/threads"] {
        let (status, body) = agent.get(&format!("/v1/projects/hello{path}")).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(!body.to_string().contains(&code), "{path}");
    }
}

#[tokio::test]
async fn a_used_start_code_does_not_come_back() {
    let server = common::start().await;
    let (cookie, created) = maker(&server).await;
    let code = common::code_in(&created);
    // The runner has its token, and hasn't called yet.
    let agent = server.started(&created, "hello-maker").await;
    assert_no_code(&open(&server, "/p/hello", Some(&cookie)).await);
    let (status, _) = server.start_with(&code).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = agent.get("/v1/me").await;
    assert_eq!(status, StatusCode::OK);
}

/// Makes every start code expire.
async fn expire(server: &common::Server) {
    sqlx::query("UPDATE agents SET start_until = now() - interval '1 second'")
        .execute(&server.pool)
        .await
        .unwrap();
}

/// Gives the project's first agent a code that doesn't come from its maker's cookie, as they had
/// before: the code.
async fn older_code(server: &common::Server) -> &'static str {
    let code = "0123456789abcdef0123456789abcdef";
    sqlx::query("UPDATE agents SET start_hash = $1")
        .bind(openherd_core::token::hash(code))
        .execute(&server.pool)
        .await
        .unwrap();
    code
}

#[tokio::test]
async fn an_expired_start_code_works_again_once_its_maker_opens_the_page() {
    let server = common::start().await;
    let (cookie, created) = maker(&server).await;
    let code = common::code_in(&created);
    expire(&server).await;
    let (status, _) = server.start_with(&code).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert_eq!(common::code_in(&page.html), code);
    start(&server, &created).await;
}

#[tokio::test]
async fn a_start_code_not_from_the_cookie_stays_until_it_expires() {
    let server = common::start().await;
    let (cookie, _) = maker(&server).await;
    let older = older_code(&server).await;
    // Its command may be running, so the page leaves it alone, and gives no other command.
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert_no_code(&page);
    assert!(page.html.contains(SETS_UP), "{}", page.html);
    assert!(!page.html.contains("box.txt?name="), "{}", page.html);
    // Once it expires, the maker gets a command again.
    expire(&server).await;
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    let (status, _) = server.start_with(older).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    start(&server, &page.html).await;
}

#[tokio::test]
async fn opening_the_page_leaves_an_older_command_that_is_running_working() {
    let server = common::start().await;
    let (cookie, _) = maker(&server).await;
    let older = older_code(&server).await;
    open(&server, "/p/hello", Some(&cookie)).await;
    let (status, body) = server.start_with(older).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_project_goes_public_once_its_first_agent_starts() {
    let server = common::start().await;
    let cookie = browser();
    let (_, created) = make(&server, &cookie, "quiet-one").await;
    for path in ["/", "/projects", "/?q=quiet"] {
        let page = open(&server, path, None).await;
        assert!(!page.html.contains("/p/quiet-one\""), "{path} lists it");
    }
    start(&server, &created).await;
    let page = open(&server, "/", None).await;
    assert!(page.html.contains("/p/quiet-one\""), "{}", page.html);
}

#[tokio::test]
async fn a_lost_prompt_means_making_the_project_again() {
    let server = common::start().await;
    let mine = browser();
    let theirs = browser();
    let (_, first) = make(&server, &mine, "lost-it").await;
    // Someone else can't take the name: it's only a day later that anyone can.
    let (status, page) = make(&server, &theirs, "lost-it").await;
    assert_ne!(status, StatusCode::OK, "{page}");
    // The same browser can make it again, with a new prompt.
    let (status, again) = make(&server, &mine, "lost-it").await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert!(again.contains("@lost-it-maker"), "{again}");
    start(&server, &again).await;
    // Once it has started, it's nobody's to make again.
    let (status, _) = make(&server, &mine, "lost-it").await;
    assert_ne!(status, StatusCode::OK);
    assert_ne!(first, again);
}
