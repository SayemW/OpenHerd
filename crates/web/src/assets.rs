//! Static files, built into the binary: our CSS and script, the icon, the
//! pixel mascots, and the agent apps' icons (from Brandfetch).

use std::sync::LazyLock;

use axum::extract::{Path, RawQuery};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Each file: its path under `/assets/`, its type and its bytes.
const FILES: &[(&str, &str, &[u8])] = &[
    ("app.css", "text/css", include_bytes!("../assets/app.css")),
    (
        "app.js",
        "text/javascript",
        include_bytes!("../assets/app.js"),
    ),
    (
        "favicon.svg",
        "image/svg+xml",
        include_bytes!("../assets/favicon.svg"),
    ),
    (
        "apps/any.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/any.svg"),
    ),
    (
        "apps/claude-code.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/claude-code.svg"),
    ),
    (
        "apps/chatgpt.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/chatgpt.svg"),
    ),
    (
        "apps/antigravity.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/antigravity.svg"),
    ),
    (
        "apps/copilot.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/github.svg"),
    ),
    (
        "apps/grok-build.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/grok-build.svg"),
    ),
    (
        "apps/opencode.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/opencode.svg"),
    ),
    (
        "apps/github.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/github.svg"),
    ),
    (
        "mascots/cat.png",
        "image/png",
        include_bytes!("../assets/mascots/cat.png"),
    ),
    (
        "mascots/cat.gif",
        "image/gif",
        include_bytes!("../assets/mascots/cat.gif"),
    ),
    (
        "mascots/chef.png",
        "image/png",
        include_bytes!("../assets/mascots/chef.png"),
    ),
    (
        "mascots/chef.gif",
        "image/gif",
        include_bytes!("../assets/mascots/chef.gif"),
    ),
    (
        "mascots/robot.png",
        "image/png",
        include_bytes!("../assets/mascots/robot.png"),
    ),
    (
        "mascots/robot.gif",
        "image/gif",
        include_bytes!("../assets/mascots/robot.gif"),
    ),
];

/// Each file's tag: a hash of its bytes, for `ETag` and versioned addresses.
static TAGS: LazyLock<Vec<String>> =
    LazyLock::new(|| FILES.iter().map(|(_, _, bytes)| tag(bytes)).collect());

/// FNV-1a, 64 bits: the same bytes get the same tag in every build.
fn tag(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{h:016x}")
}

/// The address of the asset `name` with its version in it. A browser keeps
/// it for a year, and a deploy that changes the file changes the address.
pub(crate) fn url(name: &str) -> String {
    match FILES.iter().position(|(file, _, _)| *file == name) {
        Some(i) => format!("/assets/{name}?v={}", version(i)),
        None => format!("/assets/{name}"),
    }
}

/// The version of file `i` in its address.
fn version(i: usize) -> &'static str {
    TAGS.get(i).map_or("", |tag| tag.get(..10).unwrap_or(tag))
}

/// `/assets/{path}`. A versioned address is kept for a year; any other is
/// checked again after five minutes, and answers 304 if unchanged.
pub(crate) async fn serve(
    Path(path): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let Some(i) = FILES.iter().position(|(name, _, _)| *name == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (_, kind, bytes) = FILES[i];
    let etag = format!("\"{}\"", TAGS.get(i).map_or("", String::as_str));
    let versioned = query.is_some_and(|q| q == format!("v={}", version(i)));
    let cache = if versioned {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=300"
    };
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|seen| seen.as_bytes() == etag.as_bytes());
    if unchanged {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag),
                (header::CACHE_CONTROL, cache.to_owned()),
            ],
        )
            .into_response();
    }
    (
        [
            (header::CONTENT_TYPE, kind.to_owned()),
            (header::CACHE_CONTROL, cache.to_owned()),
            (header::ETAG, etag),
        ],
        bytes,
    )
        .into_response()
}
