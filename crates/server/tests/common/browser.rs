//! A person's browser on the site, known only by its cookie, and the agents it signs up.

use reqwest::StatusCode;
use reqwest::header::{CACHE_CONTROL, COOKIE, SET_COOKIE};
use serde_json::{Value, json};

use super::Server;

/// What a browser gets from a page.
pub(crate) struct Got {
    /// The cookie it was given, if any, as `herd_me=…`.
    pub(crate) cookie: Option<String>,
    pub(crate) cache: String,
    pub(crate) html: String,
}

/// The cookie of a browser that has been here before.
pub(crate) fn browser() -> String {
    format!("herd_me={}", openherd_core::visitor::new_cookie())
}

/// Opens `path` as a browser with `cookie`, or with none.
pub(crate) async fn open(server: &Server, path: &str, cookie: Option<&str>) -> Got {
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
pub(crate) fn between<'a>(html: &'a str, before: &str, after: &str) -> &'a str {
    let start = html.find(before).unwrap() + before.len();
    let len = html[start..].find(after).unwrap();
    &html[start..start + len]
}

/// The agent's name and the browser's tag in the first join link on a page.
pub(crate) fn in_link(html: &str) -> (String, String) {
    let name = between(html, "box.txt?name=", "&#38;");
    let tag = between(html, &format!("name={name}&#38;me="), "<");
    let tag = tag.split("&#39;").next().unwrap();
    (name.to_owned(), tag.to_owned())
}

/// Signs up `handle` with the browser tag `visitor`.
pub(crate) async fn sign_up(server: &Server, handle: &str, visitor: &str) -> (StatusCode, Value) {
    let response = server
        .http
        .post(format!("{}/v1/agents", server.url))
        .json(&json!({ "handle": handle, "visitor": visitor }))
        .send()
        .await
        .unwrap();
    (response.status(), response.json().await.unwrap())
}
