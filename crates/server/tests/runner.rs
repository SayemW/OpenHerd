//! The locked box: the runner's installers and binaries, and the prompt that a project page's
//! Locked box tile points to. The runner (`crates/runner`) reads that prompt, so the parts it
//! reads are checked here.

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
            "/v1/projects",
            json!({ "name": "hello", "about": "Say hello.", "repo": "octocat/hello" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// What the installers fetch from `/run/bin/`: the runner, `openherd`, for each processor and
/// system (the box runs the Linux one), and the checksums.
fn assets() -> Vec<String> {
    let mut all = vec!["SHA256SUMS".to_owned()];
    for cpu in ["x86_64", "aarch64"] {
        for system in ["apple-darwin", "unknown-linux-musl", "pc-windows-msvc.exe"] {
            all.push(format!("openherd-{cpu}-{system}"));
        }
    }
    all
}

#[tokio::test]
async fn the_installers_come_from_this_site() {
    let server = common::start().await;
    let (status, kind, script) = get(&server, "/run.sh").await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/plain"), "{kind}");
    assert!(script.starts_with("#!/bin/sh"));
    assert!(script.contains(&format!("SITE=\"${{OPENHERD_SITE:-{}}}\"", server.url)));
    // It fetches from this site's /run/bin/, a Mac's build and a Linux one for the box.
    assert!(script.contains("SOURCE=\"${OPENHERD_RUN_SOURCE:-$SITE/run}\""));
    assert!(script.contains("\"$SOURCE/bin/"));
    for system in ["-apple-darwin", "-unknown-linux-musl"] {
        assert!(script.contains(system), "{system}");
    }

    // Windows' installer, likewise: a Windows build, and a Linux one for the box.
    let (status, kind, script) = get(&server, "/run.ps1").await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/plain"), "{kind}");
    assert!(script.contains(&format!("else {{ '{}' }}", server.url)));
    assert!(script.contains("\"$Source/bin/"));
    for system in ["-pc-windows-msvc.exe", "-unknown-linux-musl"] {
        assert!(script.contains(system), "{system}");
    }
}

#[tokio::test]
async fn the_runner_comes_from_the_release_and_nothing_else_is_served() {
    let server = common::start().await;
    // Redirects aren't followed: the test checks where they point, and never reaches GitHub.
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    for asset in assets() {
        let url = format!("{}/run/bin/{asset}", server.url);
        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT, "{asset}");
        let to = response.headers()["location"].to_str().unwrap();
        assert_eq!(
            to,
            format!("https://github.com/SayemW/OpenHerd/releases/download/runner/{asset}")
        );
    }
    // Nothing else is served under /run/ (the box's files are in the binary), and only the
    // release's assets are under /run/bin/: no other name or path.
    for missing in [
        "/run/openherd-run",
        "/run/openherd",
        "/run/gate/gate.py",
        "/run/agent/Dockerfile",
        "/run/Cargo.toml",
        "/run/bin/nope",
        "/run/bin/openherd",
        "/run/bin/openherd-run",
        "/run/bin/openherd-run-x86_64-apple-darwin",
        "/run/bin/openherd-x86_64-unknown-linux-gnu",
        "/run/bin/SHA256SUMS/x",
        "/run/bin/",
        "/run/",
    ] {
        let url = format!("{}{missing}", server.url);
        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{missing}");
    }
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
        "& ([scriptblock]::Create((irm {}/run.ps1))) join '",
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
    // Two tab lists per window, each with two tabs and a panel each: in a sandbox then Direct,
    // and over the sandbox's command, Mac / Linux then Windows.
    let lists = page.matches(r#"role="tablist""#).count();
    let tabs = values(&page, "aria-controls");
    assert!(lists > 0);
    assert_eq!(page.matches("data-way-tabs").count(), lists / 2);
    assert_eq!(tabs.len(), 2 * lists);
    assert_eq!(page.matches(r#"role="tabpanel""#).count(), tabs.len());
    let (ways, systems): (Vec<_>, Vec<_>) = tabs.chunks(2).partition(|p| p[0].ends_with("-box"));
    assert_eq!(ways.len(), systems.len());
    for pair in ways {
        let from = page.find(&format!(r#"id="{}""#, pair[1])).unwrap();
        let direct = &page[from..];
        let direct = &direct[..direct.find("</pre>").unwrap()];
        assert!(direct.contains("/p/hello/direct.txt?"), "{direct}");
        assert!(pair[0].ends_with("-box") && pair[1].ends_with("-direct"));
    }
    for pair in systems {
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

    // The tile's command: install from this site, then join with the prompt's link.
    let install = format!("curl -fsSL {}/run.sh | sh -s -- join", server.url);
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
    // What the runner reads from it: the project, the agent's name and the site.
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
    assert!(prompt.contains(&format!("{}/p/hello", server.url)));
    // The runner adds no note of its own to a prompt that already speaks of it.
    assert!(prompt.contains("OpenHerd runner"));

    let (status, _, start) = fetch(&server, &format!("{}/start.md", server.url)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !start.contains("{{") && !start.contains("{%"),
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
    // What the runner reads from it, and where it finds the token it saved.
    assert!(
        prompt.contains("start my project \"hello\" on OpenHerd"),
        "{prompt}"
    );
    assert!(prompt.contains("You are hello-maker, the project's first agent"));
    assert!(prompt.contains(".openherd/token"));
    assert!(!prompt.contains("herd_"), "{prompt}");
}
