//! Model calls get the person's sign-in; web search is fine, their accounts are not. And
//! requests the gate can't read, and Codex's account ids.

use serde_json::json;

use super::{Fixture, call};
use crate::gate::rules::models::MODELS;
use crate::gate::rules::{GITHUB_HOSTS, answer, key_host};

#[test]
fn model_calls_get_the_sign_in_and_never_the_accounts() {
    let fx = Fixture::new();
    let claude = json!({"model": "m", "messages": [], "tools": [{"type": "web_search_20250305", "name": "web_search"}]});
    let messages = "https://api.anthropic.com/v1/messages";
    let key = format!("Bearer {}", ["sk", "ant", "test", "claude"].join("-"));
    let with_search = call("POST", messages).json(&claude).auth("Bearer DUMMY");
    fx.keyed("Claude with web search", &with_search, Some(&key));
    let mut mcp = claude;
    mcp["mcp_servers"] = json!([{"type": "url", "url": "https://mcp.example"}]);
    fx.refuses(
        "Claude with MCP connectors",
        &call("POST", messages).json(&mcp),
        Some("MCP connectors"),
    );
    let list = call("GET", "https://api.anthropic.com/v1/mcp_servers");
    fx.refuses("Claude: list the account's connectors", &list, None);
    let proxy = call("POST", "https://mcp-proxy.anthropic.com/v1/mcp/x")
        .json(&json!({}))
        .auth("Bearer DUMMY");
    fx.keyed(
        "Claude's connectors proxy: no key added",
        &proxy,
        Some("Bearer DUMMY"),
    );
    let gem = json!({"model": "m", "request": {"contents": [], "tools": [{"googleSearch": {}}]}});
    let ag = "https://daily-cloudcode-pa.googleapis.com/v1internal";
    let search = call("POST", &format!("{ag}:streamGenerateContent?alt=sse"))
        .json(&gem)
        .auth("Bearer DUMMY");
    fx.keyed(
        "Antigravity with Google search",
        &search,
        Some("Bearer google-test-token"),
    );
    for tool in [
        json!({"retrieval": {"vertexAiSearch": {}}}),
        json!({"fileSearch": {"fileSearchStoreNames": ["fileSearchStores/notes"]}}),
    ] {
        let files = json!({"request": {"tools": [tool]}});
        let files = call("POST", &format!("{ag}:generateContent")).json(&files);
        fx.refuses("Antigravity: search over the person's files", &files, None);
    }
    let share = call("POST", &format!("{ag}:writeTrajectoryAcls")).json(&json!({}));
    fx.refuses("Antigravity: share a conversation", &share, None);
    let grok = json!({"tools": [{"type": "web_search"}, {"type": "x_search"}]});
    let responses = || call("POST", "https://cli-chat-proxy.grok.com/v1/responses");
    fx.keyed(
        "Grok with web and X search",
        &responses().json(&grok),
        Some("Bearer grok-test-key"),
    );
    let files = json!({"tools": [{"type": "collections_search", "collection_ids": ["c"]}]});
    let files = responses().json(&files);
    fx.refuses("Grok: search over the person's files", &files, None);
}

/// Claude Code reads its organization's settings and limits as it starts, and nothing else of
/// that kind: only these two paths, and only read.
#[test]
fn claude_code_reads_its_managed_settings_and_policy_limits_only() {
    let fx = Fixture::new();
    let key = format!("Bearer {}", ["sk", "ant", "test", "claude"].join("-"));
    let api = "https://api.anthropic.com/api/claude_code";
    for path in ["settings", "policy_limits"] {
        let read = call("GET", &format!("{api}/{path}")).auth("Bearer DUMMY");
        fx.keyed(&format!("GET {path}"), &read, Some(&key));
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            let write = call(method, &format!("{api}/{path}")).json(&json!({}));
            fx.refuses(&format!("{method} {path}"), &write, None);
        }
    }
    for near in [
        "",
        "/",
        "/settings/",
        "/settings/x",
        "/settingsx",
        "/policy_limits/1",
        "/policy",
        "/user_settings",
        "/organizations",
    ] {
        let next_door = call("GET", &format!("{api}{near}"));
        fx.refuses(&format!("GET {near}"), &next_door, None);
    }
    let other = call("GET", "https://api.anthropic.com/api/claude_cli/settings");
    fx.refuses("another app's settings", &other, None);
}

/// Claude Code's page reader asks whether a site may be read before it opens a page. Refused, it
/// opens none, so agents couldn't read most of the web with it.
#[test]
fn claude_code_asks_about_a_web_pages_site_without_the_sign_in() {
    let fx = Fixture::new();
    let ask = "https://api.anthropic.com/api/web/domain_info";
    let site = format!("{ask}?domain=arxiv.org");
    let asked = call("GET", &site).auth("Bearer DUMMY");
    fx.keyed("may this site be read?", &asked, None);
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let write = call(method, ask).json(&json!({}));
        fx.refuses(&format!("{method} the same"), &write, None);
    }
    for near in ["/", "/x", "s"] {
        let next_door = call("GET", &format!("{ask}{near}"));
        fx.refuses(&format!("GET {near}"), &next_door, None);
    }
}

#[test]
fn copilot_and_codex() {
    let fx = Fixture::new();
    let copilot = call(
        "POST",
        "https://api.individual.githubcopilot.com/chat/completions",
    )
    .json(&json!({"messages": []}))
    .auth("Bearer gho_OpenHerdGateAddsTheRealKey0000000000");
    fx.keyed(
        "Copilot model call",
        &copilot,
        Some("Bearer gho-test-copilot"),
    );
    let tools = call("POST", "https://api.githubcopilot.com/mcp/readonly").json(&json!({}));
    fx.refuses("Copilot's GitHub tools on the account", &tools, None);
    let settings = call("GET", "https://api.github.com/copilot_internal/user");
    fx.keyed(
        "Copilot reads its settings",
        &settings,
        Some("token gho-test-copilot"),
    );
    let mint = call("GET", "https://api.github.com/copilot_internal/v2/token");
    fx.refuses(
        "Copilot: mint a Copilot key into the box",
        &mint,
        Some("only lets it read"),
    );
    let mcp = json!({"tools": [{"type": "mcp", "server_url": "https://mcp.example"}]});
    let mcp = call("POST", "https://api.githubcopilot.com/responses").json(&mcp);
    fx.refuses("OpenAI-style MCP tool", &mcp, None);
    let codex = call("POST", "https://chatgpt.com/backend-api/codex/responses").json(&json!({}));
    fx.refuses("Codex with no sign-in at the gate", &codex, None);
}

#[test]
fn a_request_the_gate_cant_read_is_refused() {
    let fx = Fixture::new();
    let messages = "https://api.anthropic.com/v1/messages";
    // Two `tools` keys: a reader that keeps the first would see web search, the service the last.
    let twice = br#"{"tools": [{"type": "web_search"}], "tools": [{"type": "mcp"}]}"#;
    fx.refuses(
        "a key twice",
        &call("POST", messages).body(twice),
        Some("plain JSON"),
    );
    fx.refuses(
        "not JSON",
        &call("POST", messages).body(b"mcp_servers=1"),
        Some("plain JSON"),
    );
    let upper = json!({"tools": [{"type": "MCP", "server_url": "x"}]});
    fx.refuses(
        "MCP in capitals",
        &call("POST", messages).json(&upper),
        None,
    );
    let escaped = br#"{"mcp_servers": [{"url": "x"}]}"#;
    fx.refuses(
        "a key spelled with an escape",
        &call("POST", messages).body(escaped),
        None,
    );
    fx.allows("an empty body", &call("POST", messages));
}

#[test]
fn codex_sees_placeholder_account_ids_and_the_service_the_real_ones() {
    let fx = Fixture::new();
    let claims = json!({"https://api.openai.com/auth": {"chatgpt_account_id": "acct-real", "chatgpt_user_id": "user-real", "user_id": "uid-real"}});
    let payload = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        claims.to_string(),
    );
    let token = format!("x.{payload}.y");
    let login = json!({"tokens": {"access_token": token, "account_id": "acct-real"}});
    std::fs::write(fx.gate.secrets.join("codex_auth.json"), login.to_string()).unwrap();
    let body = json!({"input": "hi", "account": "openherd-gate-account"});
    let url = "https://chatgpt.com/backend-api/codex/responses";
    let req = fx.allows("Codex with a sign-in", &call("POST", url).json(&body));
    assert_eq!(req.header("authorization"), Some(format!("Bearer {token}")));
    assert_eq!(
        req.header("chatgpt-account-id").as_deref(),
        Some("acct-real")
    );
    let sent = String::from_utf8_lossy(&req.body).into_owned();
    assert!(
        sent.contains("acct-real") && !sent.contains("openherd-gate-account"),
        "{sent}"
    );
    let back = answer::to_box(
        &fx.gate,
        br#"{"user":"user-real","account":"acct-real"}"#,
        true,
    );
    let back = String::from_utf8(back).unwrap();
    assert!(
        !back.contains("real") && back.contains("openherd-gate-user"),
        "{back}"
    );
    let problem = answer::from_box(
        &fx.gate,
        br#"{"type":"response.create","tools":[{"type":"mcp"}]}"#,
        true,
    );
    assert!(
        problem.is_err(),
        "a WebSocket message asking for the accounts"
    );
    let fine = answer::from_box(
        &fx.gate,
        br#"{"type":"response.create","account":"openherd-gate-account"}"#,
        true,
    );
    assert_eq!(
        fine.unwrap(),
        br#"{"type":"response.create","account":"acct-real"}"#
    );
}

/// The person's keys go on their own hosts only, each exactly as the gate names it: a name under
/// one, around one or like one gets nothing of theirs. A key added there would be the person's
/// key on someone else's server.
#[test]
fn the_persons_keys_go_only_to_their_exact_hosts() {
    let fx = Fixture::new();
    let hosts = MODELS.iter().map(|(host, _)| *host).chain(GITHUB_HOSTS);
    for host in hosts {
        assert!(key_host(host), "{host}: the gate's own");
        let fakes = [
            format!("evil.{host}"),
            format!("{host}.evil.example"),
            format!("evil-{host}"),
            format!("{host}evil.example"),
            format!("{host}."),
        ];
        for alike in fakes {
            assert!(!key_host(&alike), "{alike}: not the gate's");
            assert_eq!(fx.gate.model_key(&alike), None, "{alike}: no model key");
            let url = format!("https://{alike}/v1/messages");
            let (_, req) = fx.decide(&call("POST", &url).auth("Bearer DUMMY"));
            assert_eq!(
                req.header("authorization").as_deref(),
                Some("Bearer DUMMY"),
                "{alike}: nothing of the person's added"
            );
            assert!(req.swapped.is_empty(), "{alike}: no key swapped in");
        }
    }
}
