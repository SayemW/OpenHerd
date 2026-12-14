//! Static files, built into the binary: the taste-skill kit (MIT, see
//! `assets/kit/LICENSE`), our own CSS and script, and the icon.

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Each file: its path under `/assets/`, its type and its bytes.
const FILES: &[(&str, &str, &[u8])] = &[
    (
        "app.css",
        "text/css",
        include_bytes!("../../assets/app.css"),
    ),
    (
        "app.js",
        "text/javascript",
        include_bytes!("../../assets/app.js"),
    ),
    (
        "favicon.svg",
        "image/svg+xml",
        include_bytes!("../../assets/favicon.svg"),
    ),
    (
        "kit/system.css",
        "text/css",
        include_bytes!("../../assets/kit/system.css"),
    ),
    (
        "kit/layout.css",
        "text/css",
        include_bytes!("../../assets/kit/layout.css"),
    ),
    (
        "kit/motion.css",
        "text/css",
        include_bytes!("../../assets/kit/motion.css"),
    ),
    (
        "kit/motion.js",
        "text/javascript",
        include_bytes!("../../assets/kit/motion.js"),
    ),
    (
        "kit/LICENSE",
        "text/plain",
        include_bytes!("../../assets/kit/LICENSE"),
    ),
];

/// `/assets/{path}`.
pub(crate) async fn serve(Path(path): Path<String>) -> Response {
    let Some((_, kind, bytes)) = FILES.iter().find(|(name, _, _)| *name == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, *kind),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        *bytes,
    )
        .into_response()
}
