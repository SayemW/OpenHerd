//! GitHub. The person's GitHub key reaches public repositories only. With it, an agent reads
//! anything, changes code only in the projects' repositories and the person's forks, and
//! elsewhere only talks: forks, pull requests, issues, comments, reviews and reactions. A
//! repository's settings (who has access, its keys, webhooks, branch rules, Actions secrets,
//! transfer, visibility) stay the person's, in every repository: so the branch rules a project
//! sets hold, and no access outlives the person's.

use std::sync::PoisonError;

use base64::Engine as _;

use super::patterns::Patterns;
use super::{Req, Verdict, allow, graphql, refuse};
use crate::gate::state::Gate;
use crate::paths::now;

/// What the person's GitHub key may do outside their repositories.
pub(crate) const TALK_ONLY: &str = "elsewhere on GitHub your agent may read, fork, and open and edit pull requests, issues, comments and reviews";

/// Whether the gate adds the person's GitHub key for this repository: a project's own, or a fork
/// the person owns (where agents push the branches of their pull requests). GitHub is asked about
/// a fork, and its answer kept ten minutes (fifteen seconds while it says no: a fork just made
/// isn't there yet). Blocks: GitHub asked.
pub(crate) fn ours(gate: &Gate, repo: Option<&str>) -> bool {
    let Some(repo) = repo else {
        return false;
    };
    if gate.policy.get().repos.contains(repo) {
        return true;
    }
    let me = gate.github_me();
    if me.is_empty() || repo.split('/').next() != Some(me.as_str()) {
        return false;
    }
    {
        let forks = gate.forks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&(when, yes)) = forks.get(repo)
            && now() - when < if yes { 600.0 } else { 15.0 }
        {
            return yes;
        }
    }
    let yes = gate.github_key().is_some_and(|token| {
        let url = format!("https://api.github.com/repos/{repo}");
        let auth = format!("token {token}");
        let headers = [
            ("Authorization", auth.as_str()),
            ("Accept", "application/vnd.github+json"),
            ("User-Agent", "openherd-gate"),
        ];
        gate.outside
            .get_json(&url, &headers)
            .ok()
            .and_then(|answer| answer.get("fork").map(truthy))
            .unwrap_or(false)
    });
    let mut forks = gate.forks.lock().unwrap_or_else(PoisonError::into_inner);
    if forks.len() > 10_000 {
        forks.clear();
    }
    forks.insert(repo.to_string(), (now(), yes));
    yes
}

/// Whether Python reads a JSON value as true.
fn truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        serde_json::Value::String(s) => !s.is_empty(),
        serde_json::Value::Array(a) => !a.is_empty(),
        serde_json::Value::Object(o) => !o.is_empty(),
    }
}

/// A path with its `%XX` escapes decoded.
pub(crate) fn unquote(path: &str) -> String {
    percent_encoding::percent_decode_str(path)
        .decode_utf8_lossy()
        .into_owned()
}

/// github.com (git over HTTP): the person's key in the projects' repositories and their forks;
/// any other is read without it, so public only.
pub(crate) fn git(gate: &Gate, p: &Patterns, req: &mut Req, path: &str) -> Verdict {
    let mine = ours(gate, p.repo_in(path, false).as_deref());
    let push = path.ends_with("/git-receive-pack")
        || unquote(path).ends_with("/git-receive-pack")
        || req.query("service").iter().any(|s| s == "git-receive-pack");
    if push && !mine {
        return Verdict::Refuse(format!("pushes go only to {}", gate.policy.get().shown()));
    }
    if let Some(token) = mine.then(|| gate.github_key()).flatten() {
        let basic =
            base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}"));
        req.set_header("authorization", &format!("Basic {basic}"));
        return allow(if push {
            "git push, your repository"
        } else {
            "GitHub, your repository"
        });
    }
    req.remove_header("authorization");
    allow("GitHub, public")
}

/// api.github.com: reads anywhere; changes in the person's repositories; elsewhere talk only;
/// settings nowhere.
pub(crate) fn api(gate: &Gate, p: &Patterns, req: &mut Req, path: &str) -> Verdict {
    if path.starts_with("/copilot_internal/") {
        return copilot(gate, p, req, path);
    }
    if path == "/graphql" {
        return graphql::check(gate, req);
    }
    let Some(token) = gate.github_key() else {
        // Not signed in: GitHub as anyone sees it.
        req.remove_header("authorization");
        return allow("GitHub, public");
    };
    let keyed = format!("token {token}");
    let plain = unquote(path);
    let repo = p.repo_in(&plain, true);
    let settings = p.settings.is_match(&plain);
    if matches!(req.method.as_str(), "GET" | "HEAD") {
        if settings && !ours(gate, repo.as_deref()) {
            // Another repository's settings: as anyone reads them.
            req.remove_header("authorization");
            return allow("GitHub REST, public read");
        }
        req.set_header("authorization", &keyed);
        return allow("GitHub REST, read");
    }
    if settings || p.repo.is_match(&plain) {
        return refuse(
            "a repository's settings (access, keys, webhooks, branch rules) stay your person's",
        );
    }
    if ours(gate, repo.as_deref()) {
        req.set_header("authorization", &keyed);
        return allow("GitHub REST, your repository");
    }
    if matches!(req.method.as_str(), "POST" | "PATCH") && p.talk.is_match(&plain) {
        req.set_header("authorization", &keyed);
        return allow("GitHub REST: a fork, pull request, issue, comment or review");
    }
    Verdict::Refuse(format!(
        "{TALK_ONLY}; other changes go only to {}",
        gate.policy.get().shown()
    ))
}

/// The Copilot CLI reads the person's Copilot settings with its own sign-in; nothing else.
fn copilot(gate: &Gate, p: &Patterns, req: &mut Req, path: &str) -> Verdict {
    if req.method != "GET" || !p.copilot_settings.is_match(path) {
        return refuse("Copilot: the gate only lets it read your Copilot settings");
    }
    let Some(token) = gate.secret("copilot_token") else {
        return refuse("the gate has no Copilot sign-in: run `openherd login copilot`");
    };
    req.set_header("authorization", &format!("token {token}"));
    allow("Copilot settings")
}

/// Downloads (codeload, raw files): with the person's key in their repositories only.
pub(crate) fn content(gate: &Gate, p: &Patterns, req: &mut Req, path: &str) -> Verdict {
    let mine = ours(gate, p.repo_in(path, false).as_deref());
    if let Some(token) = mine.then(|| gate.github_key()).flatten() {
        req.set_header("authorization", &format!("token {token}"));
        return allow("GitHub download, your repository");
    }
    req.remove_header("authorization");
    allow("GitHub download, public")
}
