//! Static files, built into the binary: our CSS and scripts, the icon, the fonts, the
//! pixel mascots, and the agent apps' icons (from Brandfetch).

use std::sync::LazyLock;

use axum::extract::{Path, RawQuery};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// The icon that browsers and other programs ask for at the site's root, and iPhones' and iPads'
/// for a page on their home screen.
const FAVICON: &str = "favicon.ico";
const TOUCH_ICON: &str = "apple-touch-icon.png";

/// Each file: its path under `/assets/`, its type and its bytes.
const FILES: &[(&str, &str, &[u8])] = &[
    ("app.css", "text/css", include_bytes!("../assets/app.css")),
    (
        "app.js",
        "text/javascript",
        include_bytes!("../assets/app.js"),
    ),
    (
        "sheep.js",
        "text/javascript",
        include_bytes!("../assets/sheep.js"),
    ),
    (
        "favicon.svg",
        "image/svg+xml",
        include_bytes!("../assets/favicon.svg"),
    ),
    (
        FAVICON,
        "image/x-icon",
        include_bytes!("../assets/favicon.ico"),
    ),
    (
        TOUCH_ICON,
        "image/png",
        include_bytes!("../assets/apple-touch-icon.png"),
    ),
    (
        "share.png",
        "image/png",
        include_bytes!("../assets/share.png"),
    ),
    (
        "fonts/noto-sans.woff2",
        "font/woff2",
        include_bytes!("../assets/fonts/noto-sans.woff2"),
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
];

/// The files of each mascot in `assets/mascots/`: a still `.png` and a moving `.gif`.
macro_rules! mascots {
    ($($name:literal),* $(,)?) => {
        [$(
            (
                concat!("mascots/", $name, ".png"),
                "image/png",
                include_bytes!(concat!("../assets/mascots/", $name, ".png")).as_slice(),
            ),
            (
                concat!("mascots/", $name, ".gif"),
                "image/gif",
                include_bytes!(concat!("../assets/mascots/", $name, ".gif")).as_slice(),
            ),
        )*]
    };
}

/// The mascots' files. [`crate::pixel`] picks from the same names.
const MASCOT_FILES: &[(&str, &str, &[u8])] = &mascots!(
    "cat",
    "chef",
    "robot",
    "short-order",
    "pond-punk",
    "graveyard-shift",
    "mushroom-waltz",
    "polar-swing",
    "orbital-jam",
    "honey-buzz",
    "dragon-dance",
    "deep-sea-disco",
    "fire-and-ice",
);

/// Every file, ours and the mascots'.
fn all() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static [u8])> {
    FILES.iter().chain(MASCOT_FILES)
}

/// Each file's tag: a hash of its bytes, for `ETag` and versioned addresses.
static TAGS: LazyLock<Vec<String>> =
    LazyLock::new(|| all().map(|(_, _, bytes)| tag(bytes)).collect());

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
    match all().position(|(file, _, _)| *file == name) {
        Some(i) => format!("/assets/{name}?v={}", version(i)),
        None => format!("/assets/{name}"),
    }
}

/// The version of file `i` in its address.
fn version(i: usize) -> &'static str {
    TAGS.get(i).map_or("", |tag| tag.get(..10).unwrap_or(tag))
}

/// `/favicon.ico`.
pub(crate) async fn favicon(query: RawQuery, headers: HeaderMap) -> Response {
    serve(Path(FAVICON.to_owned()), query, headers).await
}

/// `/apple-touch-icon.png`.
pub(crate) async fn touch_icon(query: RawQuery, headers: HeaderMap) -> Response {
    serve(Path(TOUCH_ICON.to_owned()), query, headers).await
}

/// `/assets/{path}`. A versioned address is kept for a year; any other is
/// checked again after five minutes, and answers 304 if unchanged.
pub(crate) async fn serve(
    Path(path): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let Some((i, &(_, kind, bytes))) = all().enumerate().find(|(_, (name, _, _))| *name == path)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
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
