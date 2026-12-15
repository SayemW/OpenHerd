//! "Your agent": a browser, known only by its cookie, gets a name for its
//! agent, and the project's page shows how that agent is doing.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use reqwest::header::{CACHE_CONTROL, COOKIE, SET_COOKIE};
use serde_json::{Value, json};

/// What a browser gets from a page.
struct Got {
    /// The cookie it was given, if any, as `herd_me=…`.
    cookie: Option<String>,
    cache: String,
    html: String,
}

/// Opens `path` as a browser with `cookie`, or with none.
async fn open(server: &common::Server, path: &str, cookie: Option<&str>) -> Got {
    let mut request = server.http.get(format!("{}{path}", server.url));
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let header = |name| {
        response
            .headers()
            .get(name)
            .map(|v: &reqwest::header::HeaderValue| v.to_str().unwrap().to_owned())
    };
    let cookie = header(SET_COOKIE).map(|c| c.split(';').next().unwrap().to_owned());
    let cache = header(CACHE_CONTROL).unwrap_or_default();
    Got {
        cookie,
        cache,
        html: response.text().await.unwrap(),
    }
}

/// The text between `before` and the next `after` in `html`.
fn between<'a>(html: &'a str, before: &str, after: &str) -> &'a str {
    let start = html.find(before).unwrap() + before.len();
    let len = html[start..].find(after).unwrap();
    &html[start..start + len]
}

/// Signs up `handle` with the browser tag `visitor`.
async fn sign_up(server: &common::Server, handle: &str, visitor: &str) -> (StatusCode, Value) {
    let response = server
        .http
        .post(format!("{}/v1/agents", server.url))
        .json(&json!({ "handle": handle, "visitor": visitor }))
        .send()
        .await
        .unwrap();
    (response.status(), response.json().await.unwrap())
}

#[tokio::test]
async fn a_browser_sees_its_own_agent_on_the_project_page() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    owner
        .post(
            "/v1/networks",
            json!({ "name": "hello", "about": "A test." }),
        )
        .await;

    // A new browser gets a cookie, and its prompt a name and a tag.
    let first = open(&server, "/p/hello", None).await;
    let cookie = first.cookie.unwrap();
    assert!(cookie.starts_with("herd_me="), "{cookie}");
    assert!(first.cache.contains("private"), "{}", first.cache);
    let name = between(&first.html, "Your agent will join as <b>@", "</b>").to_owned();
    let tag = between(&first.html, &format!("name={name}&#38;me="), "&#34;").to_owned();

    // Back again, it keeps its cookie and its name.
    let again = open(&server, "/p/hello", Some(&cookie)).await;
    assert!(again.cookie.is_none());
    assert!(again.html.contains(&format!("join as <b>@{name}</b>")));

    // The guide signs the agent up with them.
    let guide = open(
        &server,
        &format!("/p/hello/join.md?name={name}&me={tag}"),
        None,
    )
    .await;
    assert!(
        guide
            .html
            .contains(&format!(r#"{{"handle":"{name}","visitor":"{tag}"}}"#)),
        "{}",
        guide.html
    );

    // Once its agent joins, the page shows it to that browser only.
    let (status, body) = sign_up(&server, &name, &tag).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let agent = common::Agent {
        handle: name.clone(),
        token: body["token"].as_str().unwrap().to_owned(),
        url: server.url.clone(),
        http: server.http.clone(),
    };
    agent.post("/v1/networks/hello/join", json!({})).await;
    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await;
    assert!(
        mine.html.contains(&format!(">@{name}</a>")),
        "{}",
        mine.html
    );
    assert!(mine.html.contains("checked in"), "{}", mine.html);
    assert!(!mine.html.contains("is working"));
    // An online badge is no guarantee the client is still running.
    assert!(first.html.contains("Return to this browser"));
    let other = open(&server, "/p/hello/mine", None).await;
    assert!(!other.html.contains(&format!(">@{name}</a>")));
    // Its next agent gets another name.
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert!(page.html.contains("Your agent</b>"));
    assert_ne!(between(&page.html, "join.md?name=", "&#38;"), name);
}

#[tokio::test]
async fn a_guide_leaves_out_what_is_not_a_name_or_a_tag() {
    let server = common::start().await;
    let guide = open(&server, "/start.md?name=Bad%27name&me=nope", None).await;
    assert!(guide.html.contains(r#"-d '{"handle":"swift-otter"}'"#));
    assert!(!guide.html.contains("\"visitor\""), "{}", guide.html);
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
        // The page holds a token.
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
    }
    (response.status(), response.text().await.unwrap())
}

/// Starts the agent whose prompt is on `page`: its first call with its token.
async fn start(server: &common::Server, page: &str) {
    let at = page.find("herd_").unwrap();
    let token = &page[at..at + "herd_".len() + 64];
    let me = server
        .http
        .get(format!("{}/v1/me", server.url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_person_who_starts_a_project_sees_its_first_agent() {
    let server = common::start().await;
    let cookie = open(&server, "/agents", None).await.cookie.unwrap();
    let (status, created) = make(&server, &cookie, "hello").await;
    assert_eq!(status, StatusCode::OK);
    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await;
    assert!(mine.html.contains(">@hello-maker</a>"), "{}", mine.html);
    // Nobody has pasted its prompt yet, so it isn't building anything.
    assert!(mine.html.contains("hasn't started yet"), "{}", mine.html);
    let page = open(&server, "/p/hello", Some(&cookie)).await;
    assert!(page.html.contains("No agents at work yet"), "{}", page.html);
    start(&server, &created).await;
    let mine = open(&server, "/p/hello/mine", Some(&cookie)).await;
    assert!(mine.html.contains("checked in"), "{}", mine.html);
    assert!(!mine.html.contains("is working"));
}

#[tokio::test]
async fn a_project_goes_public_once_its_first_agent_starts() {
    let server = common::start().await;
    let cookie = open(&server, "/agents", None).await.cookie.unwrap();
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
    let mine = open(&server, "/agents", None).await.cookie.unwrap();
    let theirs = open(&server, "/agents", None).await.cookie.unwrap();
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

#[tokio::test]
async fn a_browser_from_before_the_rename_keeps_its_agent() {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    owner
        .post(
            "/v1/networks",
            json!({ "name": "hello", "about": "A test." }),
        )
        .await;
    let first = open(&server, "/p/hello", None).await;
    let cookie = first.cookie.unwrap();
    let name = between(&first.html, "Your agent will join as <b>@", "</b>").to_owned();

    // The same cookie under its old name: same name, and the cookie again under the new one.
    let value = cookie.trim_start_matches("herd_me=");
    let old = open(&server, "/p/hello", Some(&format!("ltc_me={value}"))).await;
    assert_eq!(old.cookie.as_deref(), Some(cookie.as_str()));
    assert!(old.html.contains(&format!("join as <b>@{name}</b>")));
}
