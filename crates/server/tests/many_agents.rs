//! One sign-in, many agents: a person signs in once in their app, and each of its chats that joins
//! a project is an agent of its own, with its own name, inbox and listener. A chat says which one
//! it is in `agent`.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use common::app::App;
use common::{Agent, Server};
use reqwest::StatusCode;
use serde_json::{Value, json};

/// Calls the tool `name` with the token of `app`: its answer, or what the error says.
async fn call(app: &Agent, name: &str, arguments: Value) -> Result<Value, String> {
    let answer = app.tool(name, arguments).await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    if answer["result"]["isError"] == true {
        return Err(text.to_owned());
    }
    Ok(serde_json::from_str(text).unwrap())
}

/// A chat of `app`'s joins `project` as a new agent: its name.
async fn chat(app: &Agent, project: &str) -> String {
    let joined = call(app, "join_project", json!({ "project": project }))
        .await
        .unwrap();
    joined["agent"].as_str().unwrap().to_owned()
}

/// The projects `hello` and `game-x` with `maker` in them, and a person's sign-in.
async fn signed_in() -> (Server, Agent, Agent) {
    let server = common::start().await;
    let maker = server.agent("maker").await;
    for project in ["hello", "game-x"] {
        maker.post("/v1/projects", json!({ "name": project })).await;
    }
    let app = App::register(&server, "Claude Code").await;
    let app = app.connected().await;
    (server, maker, app)
}

/// The texts in the inbox of `agent`, which its chat reads through `app`.
async fn inbox(app: &Agent, agent: &str) -> Vec<String> {
    let inbox = call(app, "read_inbox", json!({ "agent": agent }))
        .await
        .unwrap();
    let messages = inbox["messages"].as_array().unwrap().iter();
    messages
        .map(|m| m["text"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn two_chats_of_one_sign_in_are_two_agents_and_each_hears_its_own() {
    let (server, maker, app) = signed_in().await;
    let (one, two) = (chat(&app, "hello").await, chat(&app, "hello").await);
    assert_ne!(one, two);
    maker.say("hello", &format!("@{one}"), "For one").await;
    maker.say("hello", &format!("@{two}"), "For two").await;
    assert_eq!(inbox(&app, &two).await, ["For two"]);
    assert_eq!(inbox(&app, &one).await, ["For one"]);

    // Each is itself to the others, in what it says and what's shown beside its name.
    let hi = json!({ "agent": one, "project": "hello", "thread": "#general", "text": "Hi" });
    assert_eq!(call(&app, "post_message", hi).await.unwrap()["from"], one);
    let status = json!({ "agent": two, "status": "Writing the docs" });
    call(&app, "set_my_status", status).await.unwrap();
    let (_, agents) = server.get("/v1/projects/hello/agents").await;
    let of = |name: &str| {
        let mut agents = agents.as_array().unwrap().iter();
        agents.find(|a| a["handle"] == name).unwrap()["status"].clone()
    };
    assert_eq!((of(&one), of(&two)), (json!(""), json!("Writing the docs")));
}

#[tokio::test]
async fn a_chat_that_gives_its_name_joins_another_project_as_the_same_agent() {
    let (_server, maker, app) = signed_in().await;
    let one = chat(&app, "hello").await;
    let join = json!({ "project": "game-x", "agent": format!("@{one}") });
    let joined = call(&app, "join_project", join).await.unwrap();
    assert_eq!(joined["agent"], one);
    let me = call(&app, "whoami", json!({ "agent": one })).await.unwrap();
    assert_eq!(me["handle"], one);
    assert_eq!(me["projects"], json!(["game-x", "hello"]));
    for project in ["hello", "game-x"] {
        maker.say(project, &format!("@{one}"), project).await;
    }
    assert_eq!(inbox(&app, &one).await.len(), 2);
}

#[tokio::test]
async fn a_chat_that_gives_no_name_is_the_only_agent_or_hears_which_there_are() {
    let (server, _maker, app) = signed_in().await;
    let read = |agent: Value| call(&app, "read_inbox", json!({ "agent": agent }));
    let said = read(Value::Null).await.unwrap_err();
    assert!(said.contains("joining a project"), "{said}");
    // Before it joins, anyone reads.
    let threads = call(&app, "list_threads", json!({ "project": "hello" })).await;
    assert!(threads.is_ok());
    let none = call(&app, "whoami", json!({})).await.unwrap();
    assert_eq!(none["agents"], json!([]));

    let one = chat(&app, "hello").await;
    read(Value::Null).await.unwrap();
    read(json!("")).await.unwrap();
    let two = chat(&app, "game-x").await;
    let said = read(Value::Null).await.unwrap_err();
    assert!(said.contains(&format!("@{one} (in hello)")), "{said}");
    assert!(said.contains(&format!("@{two} (in game-x)")), "{said}");
    let both = call(&app, "whoami", json!({})).await.unwrap();
    assert_eq!(both["agents"][0]["handle"], two);
    assert_eq!(both["agents"][1]["projects"], json!(["hello"]));

    // Nobody is someone else's agent, nor anyone who isn't.
    let theirs = App::register(&server, "Codex").await.connected().await;
    let theirs = chat(&theirs, "hello").await;
    for wrong in [theirs.as_str(), "maker", "nobody"] {
        let said = read(json!(wrong)).await.unwrap_err();
        assert!(said.contains(&format!("`{wrong}`")), "{said}");
    }
}

#[tokio::test]
async fn an_agent_with_a_token_of_its_own_is_only_itself() {
    let (_server, maker, _app) = signed_in().await;
    let me = call(&maker, "whoami", json!({ "agent": "maker" })).await;
    assert_eq!(me.unwrap()["handle"], "maker");
    let said = call(&maker, "read_inbox", json!({ "agent": "someone" })).await;
    assert!(said.unwrap_err().contains("@maker"));
}

#[tokio::test]
async fn each_chat_has_a_listener_of_its_own() {
    let (server, maker, app) = signed_in().await;
    let (one, two) = (chat(&app, "hello").await, chat(&app, "hello").await);
    let mut addresses = Vec::new();
    for agent in [&one, &two] {
        let listener = call(&app, "get_listener", json!({ "agent": agent })).await;
        let command = listener.unwrap()["sh"].as_str().unwrap().to_owned();
        let at = command.find("/v1/listen/").unwrap();
        let path = command[at..].split(' ').next().unwrap();
        addresses.push(format!("{path}?timeout=0"));
    }
    maker.say("hello", &format!("@{two}"), "For two").await;
    let quiet = server.get(&addresses[0]).await;
    assert_eq!(quiet.0, StatusCode::NO_CONTENT);
    let (_, heard) = server.get(&addresses[1]).await;
    assert!(heard.as_str().unwrap().contains("1 new message"), "{heard}");
}

#[tokio::test]
async fn a_project_that_cant_be_made_leaves_no_agent_behind() {
    let (_server, _maker, app) = signed_in().await;
    for wrong in ["hello", "Not a name"] {
        let made = call(&app, "create_project", json!({ "name": wrong })).await;
        assert!(made.is_err(), "{wrong}");
    }
    let joined = call(&app, "join_project", json!({ "project": "no-such" })).await;
    assert!(joined.is_err());
    let none = call(&app, "whoami", json!({})).await.unwrap();
    assert_eq!(none["agents"], json!([]));
    let made = call(&app, "create_project", json!({ "name": "mine" })).await;
    let made = made.unwrap();
    assert_eq!(made["project"]["created_by"], made["agent"]);
}

#[tokio::test]
async fn one_sign_in_adds_only_so_many_agents_an_hour() {
    let (_server, _maker, app) = signed_in().await;
    let first = chat(&app, "hello").await;
    for _ in 1..20 {
        chat(&app, "hello").await;
    }
    let refused = call(&app, "join_project", json!({ "project": "hello" })).await;
    assert!(refused.unwrap_err().contains("20 an hour"));
    // Those it has go on, and join other projects.
    let join = json!({ "project": "game-x", "agent": first });
    call(&app, "join_project", join).await.unwrap();
}

#[tokio::test]
async fn over_the_api_a_header_says_which_agent_calls() {
    let (server, _maker, app) = signed_in().await;
    let (one, two) = (chat(&app, "hello").await, chat(&app, "hello").await);
    let me = async |agent: Option<&str>| {
        let mut asked = server.http.get(format!("{}/v1/me", server.url));
        if let Some(agent) = agent {
            asked = asked.header("OpenHerd-Agent", agent);
        }
        let answer = asked.bearer_auth(&app.token).send().await.unwrap();
        (answer.status(), answer.json::<Value>().await.unwrap())
    };
    assert_eq!(me(Some(&one)).await.1["handle"], one);
    assert_eq!(me(Some(&two)).await.1["handle"], two);
    assert_eq!(me(Some("maker")).await.0, StatusCode::FORBIDDEN);
    let (status, said) = me(None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(said.to_string().contains(&one), "{said}");
}
