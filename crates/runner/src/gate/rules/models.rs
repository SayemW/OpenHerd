//! The model services, where the gate adds the person's sign-in: on model calls only. Web search
//! and fetch are fine; the tools a service runs on the person's account (connectors to their mail
//! and files, searches over their own data) are not.

use super::patterns::Patterns;
use super::{Req, Verdict, allow, person};
use crate::gate::json::{self, Json, py_repr};
use crate::gate::state::Gate;

/// Model services by host, and their names.
pub(crate) const MODELS: [(&str, &str); 10] = [
    ("api.anthropic.com", "Claude"),
    ("chatgpt.com", "Codex"),
    ("daily-cloudcode-pa.googleapis.com", "Antigravity"),
    ("cloudcode-pa.googleapis.com", "Antigravity"),
    ("cli-chat-proxy.grok.com", "Grok Build"),
    ("api.githubcopilot.com", "Copilot"),
    ("api.individual.githubcopilot.com", "Copilot"),
    ("api.business.githubcopilot.com", "Copilot"),
    ("api.enterprise.githubcopilot.com", "Copilot"),
    ("opencode.ai", "OpenCode"),
];

/// What `openherd login` calls each service.
const SIGN_IN: [(&str, &str); 6] = [
    ("Claude", "claude"),
    ("Codex", "codex"),
    ("Antigravity", "antigravity"),
    ("Grok Build", "grok"),
    ("Copilot", "copilot"),
    ("OpenCode", "opencode"),
];

/// What Claude Code asks before it opens a web page: may this site be read? Without an answer its
/// page reader opens nothing. Anybody may ask, so the person's sign-in doesn't go with it.
const PAGE_CHECK: &str = "/api/web/domain_info";

/// Why the person's accounts stay out.
pub(crate) const ACCOUNTS_OUT: &str = "the connectors on your person's accounts (mail, calendar, files and the like) stay out of the box";

/// The model service on this host, by name.
pub(crate) fn service(host: &str) -> Option<&'static str> {
    MODELS
        .iter()
        .find(|(h, _)| *h == host)
        .map(|(_, name)| *name)
}

/// Whether TLS to `host` passes through the gate unopened: `OpenCode`, while the gate has no key for
/// it. Its free models need none, but it refuses them when the gate makes the connection. Nothing of
/// the person's could go with it, so the gate has nothing to add or to keep in bounds.
pub(crate) fn unopened(gate: &Gate, host: &str) -> bool {
    service(host) == Some("OpenCode") && gate.model_key(host).is_none()
}

/// A model service: the person's sign-in goes only on model calls.
pub(crate) fn call(gate: &Gate, p: &Patterns, req: &mut Req, path: &str) -> Verdict {
    let host = req.host.clone();
    let Some(name) = service(&host) else {
        return allow("internet");
    };
    if name == "Claude" && req.method == "GET" && path == PAGE_CHECK {
        req.remove_header("authorization");
        req.remove_header("x-api-key");
        return allow("Claude's check of a web page's site");
    }
    let calls = p.calls(name);
    let called = calls
        .iter()
        .any(|(m, re)| *m == req.method && re.is_match(path));
    if !called {
        let article = if name.starts_with(['A', 'E', 'I', 'O', 'U']) {
            "an"
        } else {
            "a"
        };
        return Verdict::Refuse(format!(
            "{host}: {} {path} is not {article} {name} model call; {ACCOUNTS_OUT}",
            req.method
        ));
    }
    if req.method == "POST"
        && let Some(problem) = account_problem(p, &req.body)
    {
        return Verdict::Refuse(problem);
    }
    let key = gate.model_key(&host);
    if key.is_none() && name != "OpenCode" {
        // OpenCode's free models need no key.
        return Verdict::Refuse(no_sign_in(gate, name));
    }
    if let Some(key) = key {
        req.remove_header("x-api-key");
        req.set_header("authorization", &key);
    }
    if host == "chatgpt.com" {
        if gate.refreshes_codex() {
            // A 401 to it refreshes it, and the request goes again: `proxy::forward`.
            req.connection = Some(crate::signin::CODEX_LOGIN.to_string());
        }
        if let Some(account) = gate.codex_tokens().1 {
            req.set_header("chatgpt-account-id", &account);
        }
        person::put_real_ids(req, &gate.real_ids());
    }
    Verdict::Allow(format!("{name} model call"))
}

/// Why a model call can't have the person's sign-in: the gate has none, or Codex's ended and
/// `ChatGPT` didn't refresh it.
fn no_sign_in(gate: &Gate, name: &str) -> String {
    if name == "Codex" && gate.codex_tokens().0.is_some() {
        return crate::gate::codex::ENDED.to_string();
    }
    let word = SIGN_IN
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("", |(_, w)| *w);
    format!("the gate has no {name} sign-in: run `openherd login {word}`")
}

/// A model request that asks the service to use the person's account: its connectors (MCP
/// servers, apps) or a search over their own files; None if it doesn't. A body the gate can't
/// read as JSON, each key once, is refused too: the service mustn't read tools the gate didn't
/// see.
pub(crate) fn account_problem(p: &Patterns, raw: &[u8]) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let Some(body) = json::strict(raw) else {
        return Some(format!(
            "the request isn't plain JSON (each key once), so the gate can't see which tools it asks for: {ACCOUNTS_OUT}"
        ));
    };
    account_tools(p, &body)
}

fn account_tools(p: &Patterns, body: &Json) -> Option<String> {
    let Json::Obj(_) = body else {
        return None;
    };
    if let Some(inner @ Json::Obj(_)) = body.get("request")
        && let Some(problem) = account_tools(p, inner)
    {
        // Code Assist wraps the model request.
        return Some(problem);
    }
    if body.get("mcp_servers").is_some_and(Json::truthy) {
        return Some(format!(
            "the request asks for MCP connectors: {ACCOUNTS_OUT}"
        ));
    }
    let Some(Json::Arr(tools)) = body.get("tools") else {
        return None;
    };
    tools.iter().find_map(|tool| {
        let Json::Obj(fields) = tool else {
            return None;
        };
        // OpenAI and Anthropic name a hosted tool by its type, Gemini by its key.
        let kind = match tool.get("type") {
            None => String::new(),
            Some(Json::Str(s)) => s.clone(),
            Some(other) => json::dumps(other),
        };
        let typed = (!matches!(kind.as_str(), "function" | "custom")).then_some(kind);
        let keys = fields
            .iter()
            .map(|(k, _)| k)
            .filter(|k| *k != "type")
            .cloned();
        let hit = typed
            .into_iter()
            .chain(keys)
            .find(|n| p.account_tools.is_match(n))?;
        Some(format!(
            "the request asks for {}: {ACCOUNTS_OUT}",
            py_repr(&hit)
        ))
    })
}
