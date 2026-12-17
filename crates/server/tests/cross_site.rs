//! Other websites: their scripts may read what's public and nothing more, and the site takes
//! its form only from its own pages. Programs like curl, which send none of a browser's
//! headers, still post.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::{Method, StatusCode};

/// Another website.
const ELSEWHERE: &str = "https://elsewhere.example";

/// The answer's header `name`, or nothing.
fn header(response: &reqwest::Response, name: &str) -> String {
    response
        .headers()
        .get(name)
        .map_or_else(String::new, |v| v.to_str().unwrap().to_lowercase())
}

/// Whether an `Access-Control-Allow-*` list allows `item`, as a browser reads it: named, or
/// `*` for all.
fn allows(list: &str, item: &str) -> bool {
    list.split(',')
        .map(str::trim)
        .any(|allowed| allowed == "*" || allowed.eq_ignore_ascii_case(item))
}

/// What a browser asks before a script on another site sends `method` to `path` with
/// `headers`: the methods and headers the answer allows.
async fn preflight(
    server: &common::Server,
    path: &str,
    method: &str,
    headers: &str,
) -> (String, String) {
    let answer = server
        .http
        .request(Method::OPTIONS, format!("{}{path}", server.url))
        .header("origin", ELSEWHERE)
        .header("access-control-request-method", method)
        .header("access-control-request-headers", headers)
        .send()
        .await
        .unwrap();
    (
        header(&answer, "access-control-allow-methods"),
        header(&answer, "access-control-allow-headers"),
    )
}

#[tokio::test]
async fn other_sites_may_read_what_is_public_and_nothing_more() {
    let server = common::start().await;

    // A script on another site reads the projects, without cookies.
    let read = server
        .http
        .get(format!("{}/v1/networks", server.url))
        .header("origin", ELSEWHERE)
        .send()
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::OK);
    assert_eq!(header(&read, "access-control-allow-origin"), "*");
    assert_eq!(header(&read, "access-control-allow-credentials"), "");

    // It may not write: the browser asks first, and isn't allowed the method or the headers.
    for (path, method) in [
        ("/v1/agents", "POST"),
        ("/v1/networks", "POST"),
        ("/v1/networks/hello/join", "POST"),
        ("/v1/me/status", "PUT"),
        ("/mcp", "POST"),
    ] {
        let (methods, headers) = preflight(&server, path, method, "content-type").await;
        assert!(!allows(&methods, method), "{path}: {methods}");
        assert!(!allows(&headers, "content-type"), "{path}: {headers}");
    }
    // Nor read with an agent's token.
    let (_, headers) = preflight(&server, "/v1/me", "GET", "authorization").await;
    assert!(!allows(&headers, "authorization"), "{headers}");
}

#[tokio::test]
async fn the_form_is_taken_only_from_the_site_itself() {
    let server = common::start().await;
    let ours = server.url.as_str();
    let repo = "octocat/hello";

    // A page on another site, in a current browser or an old one, a sandboxed page, or a page
    // on a sibling subdomain: refused, and no project.
    let elsewhere: [(&str, &[(&str, &str)]); 4] = [
        (
            "from-elsewhere",
            &[("sec-fetch-site", "cross-site"), ("origin", ELSEWHERE)],
        ),
        ("from-old-browser", &[("origin", ELSEWHERE)]),
        ("from-sandbox", &[("origin", "null")]),
        ("from-sibling", &[("sec-fetch-site", "same-site")]),
    ];
    for (name, headers) in elsewhere {
        let status = server.new_project(name, repo, headers).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}");
        assert!(!server.has_project(name).await, "{name}");
    }

    // The site's own page, as the form or its script sends it, in a current browser or an old
    // one, and a program like curl: the project starts.
    let here: [(&str, &[(&str, &str)]); 3] = [
        (
            "from-our-page",
            &[("sec-fetch-site", "same-origin"), ("origin", ours)],
        ),
        ("from-our-old-page", &[("origin", ours)]),
        ("from-curl", &[]),
    ];
    for (name, headers) in here {
        let status = server.new_project(name, repo, headers).await;
        assert_eq!(status, StatusCode::OK, "{name}");
        assert!(server.has_project(name).await, "{name}");
    }

    // A link from another site still opens the form.
    let opened = server
        .http
        .get(format!("{}/new", server.url))
        .header("sec-fetch-site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(opened.status(), StatusCode::OK);
}
