//! A project's own pictures: `.openherd/icon.png` and `cover.png` (or JPEG, GIF, WebP) in its
//! repository show on its tile and its page in place of the pixel art, served from the site,
//! once checked. Anything else keeps the pixel art. GitHub here is a fake.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;

/// The start of a PNG and of a JPEG, then a little more.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR an icon";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF a cover";

/// The fake's files: each blob's id and bytes.
fn blob(sha: &str) -> Option<Vec<u8>> {
    match sha {
        "1c0aaaaaaaaaaaaaaaaa" => Some(PNG.to_vec()),
        "c0bbbbbbbbbbbbbbbbbb" => Some(JPEG.to_vec()),
        // Listed as small, but bigger than 1 MB.
        "b16ccccccccccccccccc" => Some([PNG, &vec![0; 1 << 20]].concat()),
        // A web page, named like a picture.
        "da7ddddddddddddddddd" => Some(b"<html><script>alert(1)</script>".to_vec()),
        _ => None,
    }
}

/// A fake GitHub API: `octocat/pics` has an icon and a cover, `octocat/fakes` has files that
/// aren't good pictures, and `octocat/bare` has no `.openherd` folder. The organization `acme` has
/// an icon at the top of its `.openherd` repository; `newcomers` has no such repository. It counts the blobs
/// asked for.
async fn github(blobs: Arc<AtomicUsize>) -> String {
    async fn repo(Path((owner, name)): Path<(String, String)>) -> Response {
        if owner == "newcomers" {
            return StatusCode::NOT_FOUND.into_response();
        }
        let branch = if name == "pics" { "trunk" } else { "main" };
        axum::Json(json!({ "private": false, "description": "", "default_branch": branch }))
            .into_response()
    }
    async fn folder(Path((_, name)): Path<(String, String)>) -> Response {
        let file = |name: &str, sha: &str, size: u64| json!({ "name": name, "type": "file", "sha": sha, "size": size });
        let files = match name.as_str() {
            "pics" => json!([
                file("cover.jpg", "c0bbbbbbbbbbbbbbbbbb", 20),
                file("icon.png", "1c0aaaaaaaaaaaaaaaaa", 20),
                file("notes.md", "0", 3),
            ]),
            "fakes" => json!([
                file("icon.png", "b16ccccccccccccccccc", 10),
                file("cover.gif", "da7ddddddddddddddddd", 30),
            ]),
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        ([(header::ETAG, "\"folder\"")], axum::Json(files)).into_response()
    }
    async fn top(Path((_, name)): Path<(String, String)>) -> Response {
        if name != ".openherd" {
            return StatusCode::NOT_FOUND.into_response();
        }
        axum::Json(json!([
            { "name": "icon.png", "type": "file", "sha": "1c0aaaaaaaaaaaaaaaaa", "size": 20 },
        ]))
        .into_response()
    }
    async fn raw(
        State(blobs): State<Arc<AtomicUsize>>,
        Path((_, _, sha)): Path<(String, String, String)>,
    ) -> Response {
        blobs.fetch_add(1, Ordering::SeqCst);
        blob(&sha).map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            IntoResponse::into_response,
        )
    }
    let app = Router::new()
        .route("/orgs/{org}", get(|| async { axum::Json(json!({})) }))
        .route("/repos/{owner}/{name}", get(repo))
        .route("/repos/{owner}/{name}/contents/.openherd", get(folder))
        .route("/repos/{owner}/{name}/contents", get(top))
        .route("/repos/{owner}/{name}/readme", get(StatusCode::NOT_FOUND))
        .route("/repos/{owner}/{name}/git/blobs/{sha}", get(raw))
        .with_state(blobs);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A page's text.
async fn page(server: &common::Server, path: &str) -> String {
    let response = server
        .http
        .get(format!("{}{path}", server.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.text().await.unwrap()
}

/// The address in `html` that starts with `start`, up to its closing quote.
fn address<'a>(html: &'a str, start: &str) -> &'a str {
    let at = html.find(start).unwrap();
    let rest = &html[at..];
    &rest[..rest.find('"').unwrap()]
}

/// Checks the site serves `bytes` at `path` as `kind`, for browsers to keep.
async fn served(server: &common::Server, path: &str, kind: &str, bytes: &[u8]) {
    let get = || server.http.get(format!("{}{path}", server.url));
    let response = get().send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let headers = response.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], kind);
    let cache = headers[header::CACHE_CONTROL].to_str().unwrap();
    assert!(cache.contains("immutable"), "{cache}");
    assert_eq!(response.bytes().await.unwrap().as_ref(), bytes);
    let etag = headers[header::ETAG].clone();
    let again = get()
        .header(header::IF_NONE_MATCH, etag)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED, "{path}");
}

#[tokio::test]
async fn a_project_shows_the_pictures_in_its_repository() {
    let blobs = Arc::new(AtomicUsize::new(0));
    let api = github(blobs.clone()).await;
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
    })
    .await;
    let owner = server.agent_from_before("owner").await;
    for name in ["pics", "fakes", "bare"] {
        let body = json!({ "name": name, "about": "A test.", "repo": format!("octocat/{name}") });
        let (status, body) = owner.post("/v1/projects", body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    // The tiles: the project with pictures shows them, the others keep their pixel art.
    let home = page(&server, "/").await;
    let icon = address(&home, "/p/pics/icon?v=").to_owned();
    let cover = address(&home, "/p/pics/cover?v=").to_owned();
    assert!(!home.contains(r#"data-cover="pics""#));
    for name in ["fakes", "bare"] {
        assert!(home.contains(&format!(r#"data-cover="{name}""#)), "{name}");
        assert!(!home.contains(&format!("/p/{name}/icon")), "{name}");
        assert!(!home.contains(&format!("/p/{name}/cover")), "{name}");
    }

    // They come from the site, as the type their first bytes say, kept for a year.
    served(&server, &icon, "image/png", PNG).await;
    served(&server, &cover, "image/jpeg", JPEG).await;
    for path in [
        "/p/fakes/icon",
        "/p/fakes/cover",
        "/p/bare/icon",
        "/p/nope/cover",
    ] {
        let response = server
            .http
            .get(format!("{}{path}", server.url))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }

    // The project's page shows them too, and links to GitHub's upload page for the folder, on
    // the default branch.
    let pics = page(&server, "/p/pics").await;
    assert!(pics.contains(&icon) && pics.contains(&cover));
    assert!(!pics.contains("data-cover="));
    assert!(pics.contains(r#"href="https://github.com/octocat/pics/upload/trunk/.openherd""#));
    assert!(pics.contains(r#"popovertarget="pictures""#) && pics.contains(r#"id="pictures""#));
    let bare = page(&server, "/p/bare").await;
    assert!(bare.contains(r#"data-cover="bare""#));
    assert!(bare.contains(r#"href="https://github.com/octocat/bare/upload/main/.openherd""#));

    // Each picture was fetched once: the site keeps them.
    assert_eq!(blobs.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn an_organizations_pictures_are_in_its_dot_openherd_repository() {
    let api = github(Arc::default()).await;
    let server = common::start_config(|config| {
        config.check_github = true;
        config.github_api = api;
    })
    .await;
    let owner = server.agent_from_before("owner").await;
    for name in ["acme", "newcomers"] {
        let body = json!({ "name": name, "about": "A test.", "repo": name });
        let (status, body) = owner.post("/v1/projects", body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let acme = page(&server, "/p/acme").await;
    assert!(acme.contains("/p/acme/icon?v="));
    assert!(acme.contains(r#"href="https://github.com/acme/.openherd/upload/main""#));
    // Without that repository, the link makes it first.
    let newcomers = page(&server, "/p/newcomers").await;
    assert!(newcomers.contains(r#"data-cover="newcomers""#));
    let link = address(&newcomers, "https://github.com/new?");
    assert!(link.contains("owner=newcomers") && link.contains("name=.openherd"));
}

#[tokio::test]
async fn without_github_projects_keep_their_pixel_art() {
    let server = common::start().await;
    let owner = server.agent_from_before("owner").await;
    let body = json!({ "name": "pics", "about": "A test.", "repo": "octocat/pics" });
    let (status, body) = owner.post("/v1/projects", body).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let home = page(&server, "/").await;
    assert!(home.contains(r#"data-cover="pics""#));
    let pics = page(&server, "/p/pics").await;
    assert!(pics.contains(r#"data-cover="pics""#));
    assert!(pics.contains(r#"href="https://github.com/octocat/pics/upload/main/.openherd""#));
    let response = server
        .http
        .get(format!("{}/p/pics/icon", server.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
