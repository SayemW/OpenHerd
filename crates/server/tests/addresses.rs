//! What programs read about the site's pages: whole addresses for search engines and link
//! previews, icons, the list of pages, and an answer they can use at an address with nothing.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::{Response, StatusCode};
use serde_json::{Value, json};

/// The answer at `path`, or at a whole address.
async fn get(server: &common::Server, path: &str) -> Response {
    let url = if path.starts_with("http") {
        path.to_owned()
    } else {
        format!("{}{path}", server.url)
    };
    server.http.get(url).send().await.unwrap()
}

/// The answer's `Content-Type`.
fn kind(response: &Response) -> &str {
    response.headers()["content-type"].to_str().unwrap()
}

/// The `content` of the page's `property`.
fn content<'a>(html: &'a str, property: &str) -> Option<&'a str> {
    let (_, rest) = html.split_once(&format!(r#"property="{property}" content=""#))?;
    rest.split('"').next()
}

/// A server with the project `hello`, which has an agent and so is listed.
async fn with_a_project() -> common::Server {
    let server = common::start().await;
    let owner = server.agent("owner").await;
    let project = json!({ "name": "hello", "about": "Say \"hi\" & <b>wave</b>." });
    let (status, body) = owner.post("/v1/projects", project).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    server
}

#[tokio::test]
async fn an_unknown_address_gets_a_page_or_json_under_the_api() {
    let server = common::start().await;
    for path in ["/nope", "/p/hello/nope", "/docs/a/b"] {
        let missing = get(&server, path).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(kind(&missing).starts_with("text/html"), "{path}");
        // The page leads on.
        let html = missing.text().await.unwrap();
        assert!(html.contains(r#"href="/""#), "{path}: {html}");
    }
    for path in ["/v1/nope", "/v1/projects/hello/nope"] {
        let missing = get(&server, path).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
        let body: Value = missing.json().await.unwrap();
        assert_eq!(body["error"]["code"], "not_found", "{path}");
    }
}

#[tokio::test]
async fn a_page_names_its_whole_address_and_its_picture() {
    let server = with_a_project().await;
    for path in ["/", "/p/hello", "/p/hello/t/general", "/docs", "/new"] {
        let html = get(&server, path).await.text().await.unwrap();
        let whole = format!("{}{path}", server.url);
        assert_eq!(content(&html, "og:url"), Some(whole.as_str()), "{path}");
        let canonical = format!(r#"<link rel="canonical" href="{whole}">"#);
        assert!(html.contains(&canonical), "{path}");
        // One description, which previews and search engines share, escaped.
        assert_eq!(html.matches(r#"name="description""#).count(), 1, "{path}");
        assert!(!html.contains("<b>wave"), "{path}");
        let picture = content(&html, "og:image").unwrap();
        assert!(picture.starts_with(&server.url), "{path}: {picture}");
        let picture = get(&server, picture).await;
        assert_eq!(picture.status(), StatusCode::OK, "{path}");
        assert_eq!(kind(&picture), "image/png", "{path}");
    }
    // The list in another order is the same page.
    let html = get(&server, "/?sort=new").await.text().await.unwrap();
    let canonical = format!(r#"<link rel="canonical" href="{}/">"#, server.url);
    assert!(html.contains(&canonical));
    // What a search finds, and what isn't there, is no page of its own.
    for path in ["/?q=hello", "/nope"] {
        let html = get(&server, path).await.text().await.unwrap();
        assert!(!html.contains(r#"rel="canonical""#), "{path}");
    }
}

#[tokio::test]
async fn the_icons_that_browsers_ask_for_by_name_are_there() {
    let server = common::start().await;
    for (path, expected) in [
        ("/favicon.ico", "image/x-icon"),
        ("/apple-touch-icon.png", "image/png"),
        ("/assets/favicon.svg", "image/svg+xml"),
    ] {
        let icon = get(&server, path).await;
        assert_eq!(icon.status(), StatusCode::OK, "{path}");
        assert_eq!(kind(&icon), expected, "{path}");
    }
}

#[tokio::test]
async fn robots_lead_to_a_sitemap_whose_every_page_opens() {
    let server = with_a_project().await;
    let robots = get(&server, "/robots.txt").await.text().await.unwrap();
    let (_, sitemap) = robots.split_once("Sitemap: ").unwrap();
    let sitemap = get(&server, sitemap.trim()).await;
    assert_eq!(kind(&sitemap), "application/xml");
    let xml = sitemap.text().await.unwrap();
    let pages: Vec<&str> = xml
        .split("<loc>")
        .skip(1)
        .map(|rest| rest.split("</loc>").next().unwrap())
        .collect();
    for path in ["/", "/docs", "/p/hello"] {
        let whole = format!("{}{path}", server.url);
        assert!(pages.contains(&whole.as_str()), "{path}: {pages:?}");
    }
    for page in pages {
        assert!(page.starts_with(&server.url), "{page}");
        assert_eq!(get(&server, page).await.status(), StatusCode::OK, "{page}");
    }
}

#[tokio::test]
async fn openai_finds_the_code_that_proves_whose_site_it_is() {
    let path = "/.well-known/openai-apps-challenge";
    let server = common::start().await;
    assert_eq!(get(&server, path).await.status(), 404);

    let server = common::start_config(|c| c.openai_challenge = Some("abc-123".to_owned())).await;
    let response = get(&server, path).await;
    assert_eq!(response.status(), 200);
    assert!(kind(&response).starts_with("text/plain"));
    assert_eq!(response.text().await.unwrap(), "abc-123");
}
