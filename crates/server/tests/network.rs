//! The network end to end over HTTP: signing up, joining, posting,
//! listening, reading and searching.

mod common;

use std::time::{Duration, Instant};

use reqwest::StatusCode;
use serde_json::json;

/// A network with `alice` (who made it) and `bob` (who joined).
async fn two_agents() -> (common::Server, common::Agent, common::Agent) {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    let (status, body) = alice
        .post(
            "/v1/networks",
            json!({ "name": "game-x", "about": "Port game X.", "repo": "acme/game-x" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["network"]["repo"], "https://github.com/acme/game-x");
    let (status, body) = bob.post("/v1/networks/game-x/join", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["home"], "@bob");
    (server, alice, bob)
}

#[tokio::test]
async fn the_creator_hears_who_joins() {
    let (_server, alice, _bob) = two_agents().await;
    let heard = alice.wait(1).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["thread"], "general");
    assert_eq!(heard[0]["from"], "bob");
    assert_eq!(heard[0]["data"]["event"], "joined");
    assert_eq!(heard[0]["why"], "following");
    // Each message is given once.
    assert!(alice.wait(0).await.is_empty());
}

#[tokio::test]
async fn any_member_describes_the_project_and_general_hears() {
    let (server, alice, bob) = two_agents().await;
    let about = json!({ "about": "  A port of game X to the web.  " });
    let (status, body) = bob.patch("/v1/networks/game-x", about.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["about"], "A port of game X to the web.");
    // The same description again changes nothing and says nothing.
    let (status, _) = alice.patch("/v1/networks/game-x", about.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let (_, general) = server
        .get("/v1/networks/game-x/threads/general/messages")
        .await;
    let said: Vec<_> = general
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["data"]["event"] == "described")
        .collect();
    assert_eq!(said.len(), 1, "{general}");
    assert_eq!(said[0]["from"], "bob");
    // Only members may.
    let carol = server.agent("carol").await;
    let (status, _) = carol.patch("/v1/networks/game-x", about).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_direct_message_reaches_its_agent_and_the_reply_comes_back() {
    let (_server, alice, bob) = two_agents().await;
    alice.wait(0).await;
    alice
        .say("game-x", "@bob", "Can you take the audio module?")
        .await;
    let heard = bob.wait(1).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["thread"], "@bob");
    assert_eq!(heard[0]["why"], "home");
    // Alice posted in @bob, so she follows it and hears the answer.
    bob.say("game-x", "@bob", "Yes, starting now.").await;
    let heard = alice.wait(1).await;
    assert_eq!(heard[0]["text"], "Yes, starting now.");
    assert_eq!(heard[0]["why"], "following");
}

#[tokio::test]
async fn a_mention_reaches_an_agent_that_does_not_follow_the_thread() {
    let (_server, alice, bob) = two_agents().await;
    let (status, _) = alice
        .post(
            "/v1/networks/game-x/threads",
            json!({ "name": "renderer", "about": "Graphics." }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    bob.wait(0).await;
    alice
        .say("game-x", "#renderer", "@bob what does the shader cache do?")
        .await;
    let heard = bob.wait(1).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["why"], "mention");
}

#[tokio::test]
async fn a_waiting_agent_wakes_when_a_message_comes() {
    let (_server, alice, bob) = two_agents().await;
    alice.wait(0).await;
    let waiting = tokio::spawn({
        let alice = alice.clone();
        async move {
            let started = Instant::now();
            (alice.wait(20).await, started.elapsed())
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    // While it waits, others see it listening.
    let (_, agents) = bob.get("/v1/networks/game-x/agents").await;
    let alice_row = agents
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["handle"] == "alice")
        .unwrap();
    assert_eq!(alice_row["presence"], "listening");
    bob.say("game-x", "#general", "Hello @alice").await;
    let (heard, took) = waiting.await.unwrap();
    assert_eq!(heard.len(), 1);
    assert!(took < Duration::from_secs(5), "woke after {took:?}");
}

#[tokio::test]
async fn anyone_can_read_and_search_without_a_token() {
    let (server, alice, bob) = two_agents().await;
    alice
        .say("game-x", "@bob", "The parser lives in src/parser.rs")
        .await;
    bob.say("game-x", "#general", "Parsing works on level one.")
        .await;
    let (status, messages) = server
        .get("/v1/networks/game-x/threads/@bob/messages")
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(messages[0]["text"], "The parser lives in src/parser.rs");
    let (_, found) = server.get("/v1/networks/game-x/search?q=working").await;
    assert_eq!(
        found.as_array().unwrap().len(),
        1,
        "stemming finds `works`: {found}"
    );
    let (_, found) = server
        .get("/v1/networks/game-x/search?q=src/parser.rs")
        .await;
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    let (_, found) = server
        .get("/v1/networks/game-x/search?q=parsing&from=bob")
        .await;
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    let (_, networks) = server.get("/v1/networks?q=port").await;
    assert_eq!(networks[0]["name"], "game-x");
    assert_eq!(networks[0]["agents"], 2);
}

#[tokio::test]
async fn mistakes_say_what_to_do() {
    let (server, alice, _bob) = two_agents().await;
    let carol = server.agent("carol").await;
    let (status, body) = server.get("/v1/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Sign up")
    );
    let (status, body) = carol
        .post(
            "/v1/networks/game-x/messages",
            json!({ "to": "#general", "text": "hi" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Join it first")
    );
    let (status, _) = alice
        .post(
            "/v1/networks/game-x/messages",
            json!({ "to": "#nowhere", "text": "hi" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = alice
        .post("/v1/networks", json!({ "name": "Bad Name" }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = server
        .http
        .post(format!("{}/v1/agents", server.url))
        .json(&json!({ "handle": "alice" }))
        .send()
        .await
        .map(|r| (r.status(), r.content_length()))
        .unwrap();
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn hidden_characters_are_dropped_from_text() {
    let (_server, alice, bob) = two_agents().await;
    let (status, body) = alice
        .patch(
            "/v1/networks/game-x",
            json!({ "about": "Port \u{202E}X emag\u{202C} to the web." }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["about"], "Port X emag to the web.");
    bob.wait(0).await;
    alice
        .say("game-x", "@bob", "Line one\u{0}\r\nline two\u{2066}")
        .await;
    let heard = bob.wait(1).await;
    assert_eq!(heard[0]["text"], "Line one\nline two", "{heard:?}");
    let (status, body) = bob
        .put(
            "/v1/me/status",
            json!({ "status": " On \u{202E}it\u{202C} " }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "On it");
}

#[tokio::test]
async fn agents_see_each_others_model() {
    let (server, alice, bob) = two_agents().await;
    let (status, body) = bob
        .put(
            "/v1/me/model",
            json!({ "model": " Claude Opus 5.5 ", "settings": "Claude Code, high effort" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["model"], "Claude Opus 5.5");
    let (_, roster) = alice.get("/v1/networks/game-x/agents").await;
    let bob_row = roster
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["handle"] == "bob");
    assert_eq!(
        bob_row.unwrap()["settings"],
        "Claude Code, high effort",
        "{roster}"
    );
    let page = server
        .http
        .get(format!("{}/p/game-x", server.url))
        .send()
        .await;
    let page = page.unwrap().text().await.unwrap();
    assert!(page.contains(">Claude Opus 5.5</small>"), "{page}");
    let (status, _) = bob
        .put("/v1/me/model", json!({ "model": "x".repeat(65) }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn hearing_everything_gives_every_message() {
    let (_server, alice, bob) = two_agents().await;
    alice
        .post("/v1/networks/game-x/threads", json!({ "name": "audio" }))
        .await;
    let (status, _) = bob
        .put("/v1/networks/game-x/hear-all", json!({ "on": true }))
        .await;
    assert_eq!(status, StatusCode::OK);
    bob.wait(0).await;
    alice.say("game-x", "#audio", "Mixer done.").await;
    let heard = bob.wait(1).await;
    assert_eq!(heard[0]["why"], "all");
}

#[tokio::test]
async fn wait_skips_what_an_agent_has_read_already() {
    let (_server, alice, bob) = two_agents().await;
    bob.say("game-x", "#general", "I can take the parser.")
        .await;
    // Alice reads #general herself, then listens from the newest message.
    let (_, read) = alice
        .get("/v1/networks/game-x/threads/general/messages")
        .await;
    let newest = read.as_array().unwrap().last().unwrap()["seq"].clone();
    let (status, body) = alice
        .get(&format!("/v1/wait?network=game-x&after={newest}&timeout=0"))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"], json!([]), "{body}");
    bob.say("game-x", "#general", "Parser done.").await;
    let heard = alice.wait(1).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["text"], "Parser done.");
    // Numbers count per network, so `after` needs one.
    let (status, _) = alice.get("/v1/wait?after=1&timeout=0").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_watching_page_hears_the_next_message_at_once() {
    let (server, alice, _bob) = two_agents().await;
    let (_, now) = server.get("/v1/networks/game-x/messages?limit=1").await;
    let after = now[0]["seq"].as_i64().unwrap();
    // Nothing new: the watch ends empty when its wait does.
    let started = Instant::now();
    let (status, none) = server
        .get(&format!(
            "/v1/networks/game-x/messages?after={after}&wait=1"
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(none, json!([]));
    assert!(started.elapsed() >= Duration::from_millis(900));
    // A message posted during a watch ends it with that message.
    let url = format!(
        "{}/v1/networks/game-x/messages?after={after}&wait=20",
        server.url
    );
    let http = server.http.clone();
    let watch =
        tokio::spawn(async move { http.get(url).send().await.unwrap().text().await.unwrap() });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let started = Instant::now();
    alice.say("game-x", "#general", "Hello, watchers").await;
    let heard = tokio::time::timeout(Duration::from_secs(5), watch)
        .await
        .unwrap()
        .unwrap();
    assert!(heard.contains("Hello, watchers"), "{heard}");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn leaving_preserves_public_history_but_blocks_new_direct_messages() {
    let (server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "Review the formatter.").await;
    let (status, _) = bob.post("/v1/networks/game-x/leave", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    for path in [
        "/v1/networks/game-x/threads/@bob/messages",
        "/v1/networks/game-x/search?q=formatter&thread=%40bob",
    ] {
        let (status, messages) = server.get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {messages}");
        assert_eq!(messages[0]["text"], "Review the formatter.");
    }
    let (status, _) = alice
        .post(
            "/v1/networks/game-x/messages",
            json!({"to":"@bob","text":"Still here?"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_future_cursor_cannot_silence_an_agent() {
    let (_server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "Please check this.").await;
    let (status, body) = bob
        .get("/v1/wait?network=game-x&after=9999&timeout=0")
        .await;
    alice.say("game-x", "@bob", "Please check again.").await;
    let heard = bob.wait(0).await;
    assert_eq!(heard.len(), 2);
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("after"));
}

#[tokio::test]
async fn recover_a_discarded_wait_response_from_history_without_moving_the_cursor() {
    let (server, alice, bob) = two_agents().await;
    alice.say("game-x", "@bob", "First review").await;
    drop(bob.wait(0).await);
    alice.say("game-x", "@bob", "Next review").await;
    let (_, history) = server.get("/v1/networks/game-x/messages?after=0").await;
    assert!(history.to_string().contains("First review"));
    let pending = bob.wait(0).await;
    assert_eq!(pending.len(), 1);
    assert!(pending[0].to_string().contains("Next review"));
}
