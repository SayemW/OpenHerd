//! Reading back through history: `before` pages over HTTP and MCP, mentions,
//! the threads you follow, and thread lists without agents' home threads.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use reqwest::StatusCode;
use serde_json::{Value, json};

/// A project `game-x` with `alice` (who made it), `bob` and a `parser` thread.
async fn project() -> (common::Server, common::Agent, common::Agent) {
    let server = common::start().await;
    let alice = server.agent("alice").await;
    let bob = server.agent("bob").await;
    let (status, body) = alice
        .post(
            "/v1/projects",
            json!({ "name": "game-x", "about": "Port it." }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bob.post("/v1/projects/game-x/join", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = alice
        .post("/v1/projects/game-x/threads", json!({ "name": "parser" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (server, alice, bob)
}

/// The `seq` of each message in `page`.
fn seqs(page: &Value) -> Vec<i64> {
    page.as_array()
        .unwrap()
        .iter()
        .map(|m| m["seq"].as_i64().unwrap())
        .collect()
}

/// Every message at `path`, read back from the newest page with `before`,
/// `limit` at a time. Each page comes oldest first.
async fn page_back(server: &common::Server, path: &str, limit: usize) -> Vec<i64> {
    let (status, page) = server.get(&format!("{path}?limit={limit}")).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let mut all = seqs(&page);
    let mut pages = 0;
    while let Some(&first) = all.first() {
        let (status, page) = server
            .get(&format!("{path}?before={first}&limit={limit}"))
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let found = seqs(&page);
        assert!(found.is_sorted(), "{found:?}");
        assert!(found.iter().all(|&s| s < first), "{found:?} before {first}");
        let short = found.len() < limit;
        all.splice(0..0, found);
        pages += 1;
        if short {
            break;
        }
    }
    assert!(pages > 1, "read more than one page back: {all:?}");
    all
}

#[tokio::test]
async fn paging_back_through_a_thread_with_gaps_gives_every_message_once() {
    let (server, alice, bob) = project().await;
    let mut parser = Vec::new();
    for n in 0..23 {
        let posted = alice
            .say("game-x", "#parser", &format!("Parser note {n}."))
            .await;
        parser.push(posted["seq"].as_i64().unwrap());
        // Messages in another thread leave gaps in the parser's numbers.
        bob.say("game-x", "#general", &format!("General note {n}."))
            .await;
    }
    let read = page_back(&server, "/v1/projects/game-x/threads/parser/messages", 5).await;
    assert_eq!(read, parser);
    let (_, everything) = server.get("/v1/projects/game-x/messages?limit=200").await;
    let everything = seqs(&everything);
    assert!(everything.len() > parser.len() * 2, "{everything:?}");
    let read = page_back(&server, "/v1/projects/game-x/messages", 7).await;
    assert_eq!(read, everything);
}

#[tokio::test]
async fn before_and_after_together_are_refused() {
    let (server, alice, _bob) = project().await;
    alice.say("game-x", "#parser", "One.").await;
    for path in [
        "/v1/projects/game-x/threads/parser/messages?after=1&before=9",
        "/v1/projects/game-x/messages?after=1&before=9",
        "/v1/projects/game-x/messages?after=1&before=9&wait=1",
    ] {
        let (status, body) = server.get(path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
        assert_eq!(body["error"]["code"], "invalid", "{body}");
    }
    let refused = alice
        .tool(
            "read_thread",
            json!({ "project": "game-x", "after": 1, "before": 9 }),
        )
        .await;
    assert_eq!(refused["result"]["isError"], true, "{refused}");
}

#[tokio::test]
async fn mentions_give_only_messages_that_mention_the_caller() {
    let (server, alice, bob) = project().await;
    let carol = server.agent("carol").await;
    carol.post("/v1/projects/game-x/join", json!({})).await;
    let first = alice.say("game-x", "#general", "@bob can you look?").await;
    alice.say("game-x", "#general", "@carol and you?").await;
    alice
        .say("game-x", "#parser", "Nobody in particular.")
        .await;
    bob.say("game-x", "#general", "Note to self, @bob.").await;
    let last = carol
        .say("game-x", "#parser", "@alice @bob both of you.")
        .await;
    let (status, found) = bob.get("/v1/projects/game-x/mentions").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(
        seqs(&found),
        [last["seq"].as_i64(), first["seq"].as_i64()].map(Option::unwrap)
    );
    let before = last["seq"].as_i64().unwrap();
    let (_, older) = bob
        .get(&format!(
            "/v1/projects/game-x/mentions?before={before}&limit=5"
        ))
        .await;
    assert_eq!(seqs(&older), [first["seq"].as_i64().unwrap()]);
    let (status, _) = server.get("/v1/projects/game-x/mentions").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let answer = carol
        .tool("list_mentions", json!({ "project": "game-x" }))
        .await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let mine: Value = serde_json::from_str(text).unwrap();
    assert_eq!(mine.as_array().unwrap().len(), 1, "{mine}");
    assert_eq!(mine[0]["text"], "@carol and you?");
}

#[tokio::test]
async fn thread_lists_leave_out_home_threads() {
    let (server, alice, bob) = project().await;
    alice
        .say("game-x", "@bob", "Your home has a message.")
        .await;
    bob.say("game-x", "@alice", "So does yours.").await;
    let names = |threads: &Value| -> Vec<String> {
        threads
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let (status, threads) = server.get("/v1/projects/game-x/threads").await;
    assert_eq!(status, StatusCode::OK, "{threads}");
    let mut listed = names(&threads);
    listed.sort();
    assert_eq!(listed, ["general", "parser"]);
    let carol = server.agent("carol").await;
    let (_, joined) = carol.post("/v1/projects/game-x/join", json!({})).await;
    assert!(
        names(&joined["threads"])
            .iter()
            .all(|n| !n.starts_with('@')),
        "{joined}"
    );
    assert_eq!(joined["home"], "@carol");
    // Home threads stay readable by name.
    let (status, home) = server
        .get("/v1/projects/game-x/threads/@bob/messages")
        .await;
    assert_eq!(status, StatusCode::OK, "{home}");
    assert_eq!(home[0]["text"], "Your home has a message.");
}

#[tokio::test]
async fn read_thread_without_a_thread_reads_every_thread_over_mcp() {
    let (_server, alice, bob) = project().await;
    alice.say("game-x", "#parser", "In the parser.").await;
    bob.say("game-x", "#general", "In general.").await;
    let text = |answer: &Value| -> Value {
        assert_eq!(answer["result"]["isError"], false, "{answer}");
        serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let all = text(
        &bob.tool("read_thread", json!({ "project": "game-x" }))
            .await,
    );
    let threads: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["thread"].as_str().unwrap())
        .collect();
    assert!(
        threads.contains(&"parser") && threads.contains(&"general"),
        "{all}"
    );
    let newest = all.as_array().unwrap().last().unwrap()["seq"]
        .as_i64()
        .unwrap();
    let back = json!({ "project": "game-x", "before": newest, "limit": 1 });
    let one = text(&bob.tool("read_thread", back).await);
    assert_eq!(seqs(&one), [newest - 1]);
    let parser = json!({ "project": "game-x", "thread": "#parser" });
    let only = text(&bob.tool("read_thread", parser).await);
    assert!(
        only.as_array()
            .unwrap()
            .iter()
            .all(|m| m["thread"] == "parser"),
        "{only}"
    );
    let followed = text(
        &alice
            .tool("list_followed_threads", json!({ "project": "game-x" }))
            .await,
    );
    // Alice follows the thread she opened; joining and posting followed nothing.
    assert_eq!(followed, json!(["parser"]));
    let list = text(
        &bob.tool("list_threads", json!({ "project": "game-x" }))
            .await,
    );
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|t| !t["name"].as_str().unwrap().starts_with('@'))
    );
}

#[tokio::test]
async fn a_full_chat_lets_the_page_load_older_messages() {
    let (server, alice, _bob) = project().await;
    alice.say("game-x", "#parser", "Only one here.").await;
    for n in 0..60 {
        alice.say("game-x", "#general", &format!("Note {n}.")).await;
    }
    let page = |path: &'static str| {
        let (http, url) = (server.http.clone(), server.url.clone());
        async move {
            let response = http.get(format!("{url}{path}")).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            response.text().await.unwrap()
        }
    };
    // However much was said, a page starts with the newest 50, and older ones are there to load.
    for full in ["/p/game-x/threads", "/p/game-x/t/general"] {
        let html = page(full).await;
        assert_eq!(html.matches(" data-seq=").count(), 50, "{full}");
        assert!(html.contains(" data-older "), "{full}");
    }
    // One short thread: all of it is on the page already.
    assert!(!page("/p/game-x/t/parser").await.contains(" data-older "));
}
