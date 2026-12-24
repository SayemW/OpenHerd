//! Connecting an agent app by MCP's own sign-in: the app finds where to sign in, registers, the
//! person presses Connect on our page, and the app trades its code for a token.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use common::app::{App, CHALLENGE, VERIFIER, field};
use reqwest::StatusCode;
use serde_json::{Value, json};

#[tokio::test]
async fn an_app_finds_where_to_sign_in_from_mcps_401() {
    let server = common::start().await;
    let url = &server.url;
    let refused = server.http.post(format!("{url}/mcp")).send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    let how = refused.headers()["www-authenticate"].to_str().unwrap();
    let at = how.split('"').nth(1).unwrap().strip_prefix(&**url).unwrap();

    let (_, resource) = server.get(at).await;
    assert_eq!(resource["resource"], format!("{url}/mcp"));
    let issuer = resource["authorization_servers"][0].as_str().unwrap();
    assert_eq!(issuer, url);
    let (_, found) = server.get("/.well-known/oauth-authorization-server").await;
    assert_eq!(found["issuer"], *issuer);
    assert_eq!(found["code_challenge_methods_supported"], json!(["S256"]));
    for address in ["authorization", "token", "registration"] {
        let address = found[format!("{address}_endpoint")].as_str().unwrap();
        assert!(address.starts_with(&**url), "{address}");
    }
}

#[tokio::test]
async fn an_agent_of_the_app_is_one_the_projects_page_knows_as_the_persons() {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    maker.post("/v1/projects", json!({ "name": "hello" })).await;
    let app = App::register(&server, "Claude Code").await;
    let page = app.page().await;
    assert!(page.contains("Claude Code"), "{page}");
    let agent = app.joined("hello").await;
    let mine = app.browse("/p/hello/mine").await;
    assert!(mine.contains(&format!("@{}", agent.handle)), "{mine}");
    // Connecting again is another sign-in, with agents of its own.
    let second = app.joined("hello").await;
    assert_ne!(second.handle, agent.handle);
    assert_eq!(agent.get("/v1/me").await.1["handle"], agent.handle);
}

#[tokio::test]
async fn a_code_works_once_and_only_for_the_app_that_asked() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    let other = App::register(&server, "Other").await;
    let wrong = [
        (&other.id, VERIFIER, app.redirect.as_str()),
        (
            &app.id,
            "wrong-wrong-wrong-wrong-wrong-wrong-wrong-wrong",
            &app.redirect,
        ),
        (&app.id, VERIFIER, "http://localhost:1/other"),
    ];
    for (id, verifier, redirect) in wrong {
        let code = app.allow().await;
        let (status, body) = app.trade(&code, id, verifier, redirect).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"], "invalid_grant", "{body}");
        // A code someone tried wrongly is spent.
        let (status, _) = app.trade(&code, &app.id, VERIFIER, &app.redirect).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let code = app.allow().await;
    let (status, _) = app.trade(&code, &app.id, VERIFIER, &app.redirect).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.trade(&code, &app.id, VERIFIER, &app.redirect).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_old_code_gets_nothing() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    let code = app.allow().await;
    sqlx::query("UPDATE oauth_codes SET expires_at = now()")
        .execute(&server.pool)
        .await
        .unwrap();
    let (status, _) = app.trade(&code, &app.id, VERIFIER, &app.redirect).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_page_sends_no_one_to_an_address_the_app_didnt_register() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    for (id, redirect) in [
        (app.id.as_str(), "https://evil.example/callback"),
        (&app.id, "http://localhost:@evil.example/callback"),
        ("nobody", &app.redirect),
    ] {
        let answer = app.ask(id, redirect, CHALLENGE).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{redirect}");
        assert!(answer.headers().get("location").is_none(), "{redirect}");
    }
    // What the app got wrong itself, it hears at its own address.
    let answer = app.ask(&app.id, &app.redirect, "short").await;
    let to = answer.headers()["location"].to_str().unwrap();
    assert!(to.starts_with(&app.redirect), "{to}");
    assert_eq!(field(to, "error"), "invalid_request");
    assert_eq!(field(to, "state"), "the-state");
}

#[tokio::test]
async fn a_link_to_us_sends_no_one_on_to_another_site_by_itself() {
    let server = common::start().await;
    let there = "https://evil.example/login";
    let app = App::register_at(&server, "Codex", there).await;
    let answer = app.ask(&app.id, there, "short").await;
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    assert!(answer.headers().get("location").is_none());
}

#[tokio::test]
async fn an_app_a_person_connected_is_kept_and_one_nobody_did_goes() {
    let server = common::start().await;
    let kept = App::register(&server, "Kept").await;
    kept.connected().await;
    let gone = App::register(&server, "Gone").await;
    sqlx::query("UPDATE oauth_apps SET created_at = now() - interval '8 days'")
        .execute(&server.pool)
        .await
        .unwrap();
    App::register(&server, "New").await;
    for (app, status) in [(&kept, StatusCode::OK), (&gone, StatusCode::BAD_REQUEST)] {
        let answer = app.ask(&app.id, &app.redirect, CHALLENGE).await;
        assert_eq!(answer.status(), status);
    }
}

#[tokio::test]
async fn two_apps_that_connect_at_once_both_get_a_token() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    for _ in 0..4 {
        let (a, b) = (app.allow().await, app.allow().await);
        let (a, b) = tokio::join!(
            app.trade(&a, &app.id, VERIFIER, &app.redirect),
            app.trade(&b, &app.id, VERIFIER, &app.redirect)
        );
        assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK), "{a:?} {b:?}");
    }
}

#[tokio::test]
async fn an_app_registers_only_addresses_a_person_may_be_sent_to() {
    let server = common::start().await;
    let register = async |uris: &Value| {
        let app = json!({ "client_name": "x", "redirect_uris": uris });
        let sent = server.http.post(format!("{}/oauth/register", server.url));
        sent.json(&app).send().await.unwrap()
    };
    let many: Vec<String> = (0..11).map(|n| format!("https://ok.example/{n}")).collect();
    for uris in [
        json!([]),
        json!(["http://evil.example/cb"]),
        json!([
            "javascript:alert(1)",
            "cursor://anysphere.cursor-mcp/oauth/callback"
        ]),
        json!(many),
    ] {
        let answer = register(&uris).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{uris}");
    }

    // What Cursor sends: an address of its own kind doesn't keep out the ones it uses.
    let ours = [
        "https://www.cursor.com/agents/mcp/oauth/callback",
        "http://localhost:8787/callback",
    ];
    let theirs = "cursor://anysphere.cursor-mcp/oauth/callback";
    let answer = register(&json!([theirs, ours[0], ours[1]])).await;
    assert_eq!(answer.status(), StatusCode::CREATED);
    let app: Value = answer.json().await.unwrap();
    assert_eq!(app["redirect_uris"], json!(ours));
}

#[tokio::test]
async fn another_site_cant_press_allow() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    let sent = app.press().header("sec-fetch-site", "cross-site");
    assert_eq!(sent.send().await.unwrap().status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_first_chat_to_join_a_project_its_person_made_is_its_first_agent() {
    let server = common::start().await;
    let app = App::register(&server, "Claude Code").await;
    app.make_project("hello").await;
    let agent = app.joined("hello").await;
    assert_eq!(agent.handle, "hello-maker");
    assert_eq!(agent.get("/v1/me").await.1["projects"], json!(["hello"]));
    // The next chat is another one.
    assert_ne!(app.joined("hello").await.handle, "hello-maker");
}

/// An agent of `app`'s in another project, from before its person makes `hello`.
async fn from_before(server: &common::Server, app: &App) -> common::Agent {
    let maker = server.agent("maker").await;
    maker.post("/v1/projects", json!({ "name": "other" })).await;
    app.joined("other").await
}

/// `agent` joins `hello` as itself: the answer.
async fn joins_hello(agent: &common::Agent) -> Value {
    let join = json!({ "project": "hello", "agent": agent.handle });
    let answer = agent.tool("join_project", join).await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

#[tokio::test]
async fn an_agent_from_before_takes_the_place_of_the_first_one() {
    let server = common::start().await;
    let app = App::register(&server, "Claude Code").await;
    let agent = from_before(&server, &app).await;
    app.make_project("hello").await;
    let joined = joins_hello(&agent).await;
    assert_eq!(joined["project"]["created_by"], agent.handle);
    assert_eq!(joined["project"]["agents"], 1);
    let agents = joined["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 1, "{agents:?}");
    // The project shows on Explore: its creator has started.
    let (_, listed) = server.get("/v1/projects").await;
    assert!(listed.to_string().contains("hello"), "{listed}");
}

#[tokio::test]
async fn taking_the_first_ones_place_loses_nobodys_messages() {
    let server = common::start().await;
    let app = App::register(&server, "Claude Code").await;
    let agent = from_before(&server, &app).await;
    app.make_project("hello").await;
    let other = server.agent("other").await;
    other.post("/v1/projects/hello/join", json!({})).await;
    other.say("hello", "@hello-maker", "A long question").await;
    joins_hello(&agent).await;
    let home = "/v1/projects/hello/threads/@hello-maker/messages";
    let (status, kept) = server.get(home).await;
    assert_eq!(status, StatusCode::OK, "{kept}");
    assert!(kept.to_string().contains("A long question"), "{kept}");
}

#[tokio::test]
async fn a_first_agent_whose_box_never_ran_it_is_replaced_too() {
    let server = common::start().await;
    let app = App::register(&server, "Claude Code").await;
    let page = app.make_project("hello").await;
    // The box's command got its token, and never used it.
    let (status, _) = server.start_with(&common::code_in(&page)).await;
    assert_eq!(status, StatusCode::OK);
    let agent = app.joined("hello").await;
    assert_ne!(agent.handle, "hello-maker");
    let (_, project) = server.get("/v1/projects/hello").await;
    assert_eq!(project["created_by"], agent.handle);
}

#[tokio::test]
async fn someone_elses_agent_doesnt_take_a_new_projects_first_place() {
    let server = common::start().await;
    let theirs = App::register(&server, "Codex").await;
    App::register(&server, "Codex")
        .await
        .make_project("hello")
        .await;
    assert_ne!(theirs.joined("hello").await.handle, "hello-maker");
    let (_, project) = server.get("/v1/projects/hello").await;
    assert_eq!(project["created_by"], "hello-maker");
}

#[tokio::test]
async fn cancel_takes_the_person_back_to_the_app_with_no_agent() {
    let server = common::start().await;
    let app = App::register(&server, "Codex").await;
    let page = app.page().await;
    let back = page
        .split("href=\"")
        .skip(1)
        .find(|link| link.starts_with(&app.redirect))
        .unwrap();
    let back = back.split('"').next().unwrap();
    let back = back.replace("&#38;", "&").replace("&amp;", "&");
    assert_eq!(field(&back, "error"), "access_denied");
    assert_eq!(field(&back, "state"), "the-state");
}
