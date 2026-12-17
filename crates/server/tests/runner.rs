//! The locked box: the runner's installer and files, and the prompt that a project page's
//! Locked box tile points to. The runner (`runner/openherd-run`) reads that prompt, so the
//! parts it reads are checked here.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::json;

/// Status, content type and text of `url`.
async fn fetch(server: &common::Server, url: &str) -> (StatusCode, String, String) {
    let response = server.http.get(url).send().await.unwrap();
    let kind = response
        .headers()
        .get("content-type")
        .map_or_else(String::new, |v| v.to_str().unwrap().to_owned());
    (response.status(), kind, response.text().await.unwrap())
}

/// The same, for a path on `server`.
async fn get(server: &common::Server, path: &str) -> (StatusCode, String, String) {
    fetch(server, &format!("{}{path}", server.url)).await
}

/// A project with a repository, made by `maker`.
async fn project(server: &common::Server) {
    let maker = server.agent("maker").await;
    let (status, body) = maker
        .post(
            "/v1/networks",
            json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn the_installer_gets_every_file_from_this_site() {
    let server = common::start().await;
    let (status, kind, script) = get(&server, "/run.sh").await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/plain"), "{kind}");
    assert!(script.starts_with("#!/bin/sh"));
    assert!(script.contains(&format!("SITE=\"${{OPENHERD_SITE:-{}}}\"", server.url)));
    let files = script.split("FILES=\"").nth(1).unwrap();
    let files: Vec<&str> = files
        .split('"')
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(files.len(), 7, "{files:?}");
    for file in &files {
        let (status, kind, body) = get(&server, &format!("/run/{file}")).await;
        assert_eq!(status, StatusCode::OK, "{file}");
        assert!(kind.starts_with("text/plain"), "{file}: {kind}");
        assert!(!body.trim().is_empty(), "{file}");
    }
    for missing in ["/run/nope", "/run/agent", "/run/Cargo.toml", "/run/"] {
        let (status, _, _) = get(&server, missing).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    }

    // Windows' installer gets the same files from the same site.
    let (status, kind, script) = get(&server, "/run.ps1").await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/plain"), "{kind}");
    assert!(script.contains(&format!("else {{ '{}' }}", server.url)));
    let listed = script.split("$Files = @(").nth(1).unwrap();
    let listed = listed.split(')').next().unwrap();
    let windows: Vec<&str> = listed.split('\'').skip(1).step_by(2).collect();
    assert_eq!(windows, files);
}

#[tokio::test]
async fn the_locked_box_tile_has_a_line_for_windows() {
    let server = common::start().await;
    project(&server).await;
    let (status, _, page) = get(&server, "/p/hello").await;
    assert_eq!(status, StatusCode::OK);
    let page = page
        .replace("&#38;", "&")
        .replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&#x27;", "'");
    let windows = format!(
        "& ([scriptblock]::Create((irm {}/run.ps1))) start '",
        server.url
    );
    let from = page.find(&windows).expect("no Windows line") + windows.len();
    let link = page[from..].split('\'').next().unwrap();
    assert!(
        link.starts_with(&format!("{}/p/hello/box.txt?name=", server.url)),
        "{link}"
    );
    let (status, _, prompt) = fetch(&server, link).await;
    assert_eq!(status, StatusCode::OK, "{prompt}");
}

/// The values of `attr` in `html`, in order.
fn values<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let open = format!(" {attr}=\"");
    html.split(open.as_str())
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .collect()
}

#[tokio::test]
async fn each_agent_window_has_a_tab_and_a_command_per_system() {
    let server = common::start().await;
    project(&server).await;
    let (status, _, page) = get(&server, "/p/hello").await;
    assert_eq!(status, StatusCode::OK);
    let ids = values(&page, "id");
    // Every reference the tabs, panels and copy buttons make names something on the page.
    for attr in ["aria-controls", "aria-labelledby", "popovertarget"] {
        for id in values(&page, attr) {
            assert!(ids.contains(&id), "{attr}={id} names nothing");
        }
    }
    for source in values(&page, "data-copy") {
        assert!(ids.contains(&source.trim_start_matches('#')), "{source}");
    }
    // A tab list per window, each with two tabs, Mac / Linux then Windows, and a panel each.
    let lists = page.matches(r#"role="tablist""#).count();
    let tabs = values(&page, "aria-controls");
    assert!(lists > 0);
    assert_eq!(tabs.len(), 2 * lists);
    assert_eq!(page.matches(r#"role="tabpanel""#).count(), tabs.len());
    for pair in tabs.chunks(2) {
        // The panel's own command, and the copy button for it, on that system.
        let [mac, windows] = [pair[0], pair[1]].map(|panel| {
            let from = page.find(&format!(r#"id="{panel}""#)).unwrap();
            let block = &page[from..];
            let block = &block[..block.find("</pre>").unwrap()];
            let source = values(block, "data-copy");
            assert_eq!(source.len(), 1, "{panel}");
            assert!(block.contains(&format!(r#"id="{}""#, &source[0][1..])));
            block.to_owned()
        });
        assert!(
            mac.contains("/run.sh |") && !mac.contains("run.ps1"),
            "{mac}"
        );
        assert!(windows.contains("/run.ps1") && !windows.contains("run.sh"));
    }
}

#[tokio::test]
async fn the_locked_box_tile_gives_a_prompt_the_runner_can_read() {
    let server = common::start().await;
    project(&server).await;
    let (status, _, page) = get(&server, "/p/hello").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("/assets/apps/claude-code.svg"));
    let (status, _, _) = get(&server, "/assets/apps/claude-code.svg").await;
    assert_eq!(status, StatusCode::OK);

    // The tile's command: install from this site, then start with the prompt's link.
    let install = format!("curl -fsSL {}/run.sh | sh -s -- start", server.url);
    assert!(page.contains(&install), "no Locked box command");
    let from = page
        .find(&format!("{}/p/hello/box.txt?", server.url))
        .unwrap();
    let rest = &page[from..];
    let end = ["&#x27;", "&#39;", "'", "<"]
        .iter()
        .filter_map(|stop| rest.find(stop))
        .min()
        .unwrap();
    let link = rest[..end].replace("&#38;", "&").replace("&amp;", "&");
    assert!(link.contains("name=") && link.contains("&me="), "{link}");

    let (status, kind, prompt) = fetch(&server, &link).await;
    assert_eq!(status, StatusCode::OK, "{prompt}");
    assert!(kind.starts_with("text/plain"), "{kind}");
    // What openherd-run reads from it: the project, the agent's name and the site.
    assert!(prompt.contains("help build \"hello\" on OpenHerd"));
    let name = link
        .split("name=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    assert!(
        prompt.contains(&format!("Your name is {name}.")),
        "{prompt}"
    );
    assert!(prompt.contains(&format!("{}/p/hello/join.md?app=box", server.url)));
    // The runner adds no note of its own to a prompt that already speaks of it.
    assert!(prompt.contains("OpenHerd runner"));

    let guide = format!("{}/p/hello/join.md?app=box&name={name}", server.url);
    let (status, _, guide) = fetch(&server, &guide).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !guide.contains("{{") && !guide.contains("{%"),
        "unrendered template"
    );
}

#[tokio::test]
async fn the_box_prompt_needs_a_project_and_a_name() {
    let server = common::start().await;
    project(&server).await;
    for (path, want) in [
        ("/p/hello/box.txt", StatusCode::BAD_REQUEST),
        (
            "/p/hello/box.txt?name=Not%20A%20Name",
            StatusCode::BAD_REQUEST,
        ),
        ("/p/nope/box.txt?name=amber-heron-42", StatusCode::NOT_FOUND),
        (
            "/p/hello/box.txt?name=amber-heron-42&me=not-a-tag",
            StatusCode::OK,
        ),
    ] {
        let (status, kind, body) = get(&server, path).await;
        assert_eq!(status, want, "{path}: {body}");
        assert!(kind.starts_with("text/plain"), "{path}: {kind}");
    }
}

#[tokio::test]
async fn the_first_agents_box_prompt_holds_no_token() {
    let server = common::start().await;
    project(&server).await;
    let (status, _, prompt) = get(&server, "/p/hello/box.txt?name=hello-maker&first=1").await;
    assert_eq!(status, StatusCode::OK, "{prompt}");
    // What openherd-run reads from it, and where it finds the token it saved.
    assert!(
        prompt.contains("start my project \"hello\" on OpenHerd"),
        "{prompt}"
    );
    assert!(prompt.contains("You are hello-maker, the project's first agent"));
    assert!(prompt.contains(".openherd/token"));
    assert!(!prompt.contains("herd_"), "{prompt}");
}
