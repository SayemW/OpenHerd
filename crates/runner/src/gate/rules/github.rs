//! GitHub. The person's GitHub key reaches public repositories only. With it, an agent reads
//! anything, changes code only in the projects' repositories and the person's forks, and
//! elsewhere only talks: forks, pull requests, issues, comments, reviews and reactions. A
//! repository's settings (who has access, its keys, webhooks, branch rules, Actions secrets,
//! transfer, visibility) stay the person's, in every repository: so the branch rules a project
//! sets hold, and no access outlives the person's. A project of an organization has all its
//! repositories, and new ones may be made there; elsewhere, making one stays the person's.

use std::sync::PoisonError;

use base64::Engine as _;

use super::patterns::Patterns;
use super::{Req, Verdict, allow, graphql, refuse, spelled};
use crate::gate::state::Gate;
use crate::paths::now;

/// What the person's GitHub key may do outside their repositories.
pub(crate) const TALK_ONLY: &str = "elsewhere on GitHub your agent may read, fork, and open and edit pull requests, issues, comments and reviews";

/// The parts of api.github.com with rules of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// `/copilot_internal/…`: the Copilot CLI's settings, read with its own sign-in.
    Copilot,
    /// `/graphql`.
    Graphql,
    /// `/user`: who's signed in. Its answer loses the person's details.
    Account,
    /// Everything else: REST's rules.
    Rest,
}

/// The part of api.github.com a path (without its query) is for, read from its one spelling
/// ([`spelled`]): capitals, escapes or a trailing `/` reach the same rule.
pub(crate) fn part(path: &str) -> Part {
    let path = spelled(path);
    if path == "/copilot_internal" || path.starts_with("/copilot_internal/") {
        Part::Copilot
    } else if path == "/graphql" {
        Part::Graphql
    } else if path == "/user" {
        Part::Account
    } else {
        Part::Rest
    }
}

/// Whether the gate adds the person's GitHub key for this repository: a project's, or a fork
/// the person owns (where agents push the branches of their pull requests). GitHub is asked about
/// a fork, and its answer kept ten minutes (fifteen seconds while it says no: a fork just made
/// isn't there yet). Blocks: GitHub asked.
pub(crate) fn ours(gate: &Gate, repo: Option<&str>) -> bool {
    let Some(repo) = repo else {
        return false;
    };
    if gate.policy.get().has(repo) {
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
    let yes = ask(gate, &format!("https://api.github.com/repos/{repo}"))
        .is_some_and(|answer| answer.get("fork").is_some_and(truthy));
    let mut forks = gate.forks.lock().unwrap_or_else(PoisonError::into_inner);
    if forks.len() > 10_000 {
        forks.clear();
    }
    forks.insert(repo.to_string(), (now(), yes));
    yes
}

/// The repository a pull request's branch is in, which may be another than the pull request's;
/// None if GitHub doesn't say. Blocks: GitHub asked.
fn branch_repo(gate: &Gate, repo: Option<&str>, pull: &str) -> Option<String> {
    let repo = repo?;
    let number: u64 = pull.parse().ok()?;
    let answer = ask(
        gate,
        &format!("https://api.github.com/repos/{repo}/pulls/{number}"),
    )?;
    let name = answer.pointer("/head/repo/full_name")?.as_str()?;
    Some(name.to_lowercase())
}

/// GitHub's answer to a read with the person's key. Blocks.
fn ask(gate: &Gate, url: &str) -> Option<serde_json::Value> {
    let auth = format!("token {}", gate.github_key()?);
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/vnd.github+json"),
        ("User-Agent", "openherd-gate"),
    ];
    gate.outside.get_json(url, &headers).ok()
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

/// The path to a branch or tag with the slashes of its name written out: `gh` escapes them when it
/// deletes one (`git/refs/heads%2Ffeature`), and the rules read no path with an escaped slash. It
/// goes on to GitHub as the rules read it. None for any other path.
pub(crate) fn plain_ref(p: &Patterns, path: &str) -> Option<String> {
    let (start, rest) = path.split_at(p.git_ref.find(path)?.end());
    let (name, query) = rest.split_at(rest.find('?').unwrap_or(rest.len()));
    let name = name.replace("%2F", "/").replace("%2f", "/");
    Some(format!("{start}{name}{query}"))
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
    let plain = unquote(path);
    match part(path) {
        Part::Copilot => return copilot(gate, p, req, path),
        Part::Graphql => return graphql::check(gate, req),
        Part::Account | Part::Rest => {}
    }
    let Some(token) = gate.github_key() else {
        // Not signed in: GitHub as anyone sees it.
        req.remove_header("authorization");
        return allow("GitHub, public");
    };
    let repo = p.repo_in(&plain, true);
    if matches!(req.method.as_str(), "GET" | "HEAD") {
        if p.settings.is_match(&plain) && !ours(gate, repo.as_deref()) {
            // Another repository's settings: as anyone reads them.
            req.remove_header("authorization");
            return allow("GitHub REST, public read");
        }
        req.set_header("authorization", &format!("token {token}"));
        return allow("GitHub REST, read");
    }
    let verdict = change(gate, p, &req.method, &plain, repo.as_deref());
    if matches!(verdict, Verdict::Allow(_)) {
        req.set_header("authorization", &format!("token {token}"));
    }
    verdict
}

/// A change by REST, to the decoded `path`: in the person's repositories, a new one in a
/// project's organization, or talk; never a repository's settings, a new repository from a
/// template, the approval a run waits for, or another repository's branch that a pull request
/// is from.
fn change(gate: &Gate, p: &Patterns, method: &str, path: &str, repo: Option<&str>) -> Verdict {
    if p.settings.is_match(path) || p.repo.is_match(path) {
        return refuse(
            "a repository's settings (access, keys, webhooks, branch rules) stay your person's",
        );
    }
    if p.generate.is_match(path) {
        return refuse("making a repository from a template stays your person's");
    }
    if p.approval.is_match(path) {
        return refuse("approving a run that waits for a reviewer stays your person's");
    }
    if let Some(pull) = p.update_branch.captures(path)
        && !ours(gate, branch_repo(gate, repo, &pull[1]).as_deref())
    {
        return Verdict::Refuse(format!(
            "this pull request's branch isn't in {}",
            gate.policy.get().shown()
        ));
    }
    if ours(gate, repo) {
        return allow("GitHub REST, your repository");
    }
    let org = p.new_repo.captures(path).filter(|_| method == "POST");
    if org.is_some_and(|c| gate.policy.get().has_org(&c[1])) {
        return allow("GitHub REST: a new repository in the project's organization");
    }
    if matches!(method, "POST" | "PATCH") && p.talk.is_match(path) {
        return allow("GitHub REST: a fork, pull request, issue, comment or review");
    }
    Verdict::Refuse(format!(
        "{TALK_ONLY}; other changes go only to {}",
        gate.policy.get().shown()
    ))
}

/// The Copilot CLI reads the person's Copilot settings with its own sign-in; nothing else. Its
/// sign-in goes on those paths as the CLI sends them, spelled no other way.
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

/// uploads.github.com, where a release's files go: with the person's key to the releases of their
/// repositories, and nothing else.
pub(crate) fn upload(gate: &Gate, p: &Patterns, req: &mut Req, path: &str) -> Verdict {
    let plain = unquote(path);
    let file = req.method == "POST" && p.release_file.is_match(&plain);
    let mine = file && ours(gate, p.repo_in(&plain, true).as_deref());
    let Some(token) = mine.then(|| gate.github_key()).flatten() else {
        return Verdict::Refuse(format!(
            "uploads go only to the releases of {}",
            gate.policy.get().shown()
        ));
    };
    req.set_header("authorization", &format!("token {token}"));
    allow("GitHub, a release's file, your repository")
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
