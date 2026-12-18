//! `gate_check.py`: the person's details and their accounts stay at the gate.

use serde_json::{Value, json};

use super::{Fixture, call};
use crate::gate::rules::answer;

/// The answer the box gets for a GET of `url` that the service answered with `body`.
fn answer(fx: &Fixture, url: &str, body: &Value) -> Value {
    let req = call("GET", url).req();
    let sent = body.to_string();
    match answer::rewrite(&fx.gate, &req, sent.as_bytes()) {
        Some(changed) => serde_json::from_slice(&changed.body).unwrap(),
        None => body.clone(),
    }
}

#[test]
fn the_persons_email_name_and_instructions_stay_at_the_gate() {
    let fx = Fixture::new();
    let person = "sam@example.com";
    let profile = json!({
        "account": {"uuid": "a1", "email_address": person, "full_name": "Sam Doe", "has_claude_max": true},
        "organization": {"uuid": "o1", "name": format!("{person}'s Organization")},
    });
    let got = answer(&fx, "https://api.anthropic.com/api/oauth/profile", &profile);
    let text = got.to_string();
    assert!(
        !text.contains(person) && !text.contains("Sam"),
        "Claude's profile: no email or name: {text}"
    );
    assert_eq!(got["account"]["uuid"], "a1", "Claude's profile: ids kept");
    assert_eq!(
        got["account"]["has_claude_max"], true,
        "Claude's profile: the plan kept"
    );
    let settings = json!({"user_id": "u1", "custom_instructions": "I live in Lisbon", "communication_guide": "x"});
    let got = answer(
        &fx,
        "https://chatgpt.com/backend-api/wham/settings/user",
        &settings,
    );
    let want = json!({"user_id": "u1", "custom_instructions": "", "communication_guide": ""});
    assert_eq!(
        got, want,
        "Codex's settings: no instructions of the person's"
    );
    let usage = json!({"email": person, "plan_type": "plus"});
    let got = answer(&fx, "https://chatgpt.com/backend-api/wham/usage", &usage);
    let want = json!({"email": "agent@openherd.invalid", "plan_type": "plus"});
    assert_eq!(got, want, "Codex's usage: no email, the plan kept");
    let user = json!({"login": "me", "name": "Sam Doe", "email": person});
    let got = answer(&fx, "https://api.github.com/user", &user);
    let want = json!({"login": "me", "name": "OpenHerd agent", "email": "agent@openherd.invalid"});
    assert_eq!(
        got, want,
        "GitHub's /user: the login kept, no name or email"
    );
    let issue = json!({"body": format!("mail {person}"), "user": {"name": "x"}});
    let got = answer(
        &fx,
        "https://api.github.com/repos/owner/project/issues/1",
        &issue,
    );
    assert_eq!(got, issue, "other answers stay as they are");
}

#[test]
fn githubs_user_loses_the_persons_details_however_its_path_is_spelled() {
    let fx = Fixture::new();
    let user = json!({"login": "me", "name": "Sam Doe", "email": "sam@example.com"});
    let want = json!({"login": "me", "name": "OpenHerd agent", "email": "agent@openherd.invalid"});
    for path in ["/User", "/%75ser", "/user/", "/USER?per_page=1"] {
        let url = format!("https://api.github.com{path}");
        assert!(
            answer::wanted(&fx.gate, &call("GET", &url).req()),
            "{path}: the gate reads its answer"
        );
        assert_eq!(answer(&fx, &url, &user), want, "{path}");
    }
}

#[test]
fn a_policy_from_before_that_turned_accounts_on_changes_nothing() {
    let fx = Fixture::new();
    // An older runner wrote `"accounts": true` when the person turned them on.
    fx.policy_with(&["someone/else"], json!({"accounts": true}));
    let claude = json!({
        "model": "m",
        "messages": [],
        "mcp_servers": [{"type": "url", "url": "https://mcp.example"}],
    });
    let messages = call("POST", "https://api.anthropic.com/v1/messages").json(&claude);
    fx.refuses(
        "Claude with MCP connectors",
        &messages,
        Some("MCP connectors"),
    );
    let list = call("GET", "https://api.anthropic.com/v1/mcp_servers");
    fx.refuses("Claude: the account's connectors", &list, None);
    let apps = call("POST", "https://chatgpt.com/backend-api/ps/mcp").json(&json!({}));
    fx.refuses("Codex: ChatGPT's apps", &apps, None);
    let tools = call("POST", "https://api.githubcopilot.com/mcp/readonly").json(&json!({}));
    fx.refuses("Copilot's GitHub tools", &tools, None);
}
