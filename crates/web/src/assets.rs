//! Static files, built into the binary: our CSS and script, the icon, the
//! pixel mascots, and the agent apps' icons (from Brandfetch).

use axum::extract::Path;
use axum::http::{StatusCode, header};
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
        "apps/codex.svg",
        "image/svg+xml",
        include_bytes!("../assets/apps/codex.svg"),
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
