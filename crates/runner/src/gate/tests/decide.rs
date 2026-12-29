//! What the gate decides: the internet, this computer and its network, OpenHerd's keys, GitHub
//! with the person's key, forks, Google's placeholder sign-in, and where the gate connects.

use serde_json::{Value, json};

use super::{Check, Fixture, REPO, SITE, call};
use crate::gate::net::{LOCAL, Refusal};
use crate::gate::rules::{DUMMY, Verdict, answer};

#[test]
fn the_internet_is_open_the_persons_computer_and_network_are_not() {
    let fx = Fixture::new();
    fx.allows("a web page", &call("GET", "https://example.com/"));
    fx.allows(
        "a POST to an API",
        &call("POST", "https://example.com/api").json(&json!({"q": 1})),
    );
    fx.allows(
        "a package registry",
        &call("GET", "https://registry.npmjs.org/left-pad"),
    );
    fx.names.set("printer.example", &["192.168.1.40"]);
    for host in [
        "localhost",
        "host.docker.internal",
        "127.0.0.1",
        "192.168.1.1",
        "10.0.0.1",
        "169.254.169.254",
        "openherd-box",
        "router.lan",
        "[::1]",
        "printer.example",
    ] {
        let name = format!("this computer or its network ({host})");
        fx.refuses(
            &name,
            &call("GET", &format!("http://{host}/")),
            Some("network"),
        );
    }
    fx.allows("another port", &call("GET", "https://example.com:8443/"));
    let url = format!("http://api.github.com/repos/{REPO}");
    fx.refuses("a key over plain HTTP", &call("GET", &url), Some("HTTPS"));
    let url = format!("http://{SITE}/v1/wait");
    fx.refuses(
        "OpenHerd over plain HTTP",
        &call("GET", &url),
        Some("HTTPS"),
    );
}

#[test]
fn a_sign_up_keeps_the_real_openherd_key_at_the_gate() {
    let fx = Fixture::new();
    let real = format!("herd_{}test{}", "0".repeat(8), "1".repeat(28));
    let sent =
        format!(r#"{{"handle":"gate-check","token":"{real}","next":["Save the token now."]}}"#);
    let signup = call("POST", &format!("https://{SITE}/v1/agents")).req();
    assert!(
        answer::wanted(&fx.gate, &signup),
        "the gate reads a sign-up's answer"
    );
    let changed = answer::rewrite(&fx.gate, &signup, sent.as_bytes()).unwrap();
    let got = String::from_utf8(changed.body).unwrap();
    let found = regex::Regex::new("herd_gate_[0-9a-f]{32}").unwrap();
    let placeholder = found.find(&got).unwrap().as_str().to_string();
    assert!(
        !got.contains(&real),
        "sign-up: the real key is gone from the answer"
    );
    assert_eq!(
        got,
        sent.replace(&real, &placeholder),
        "sign-up: only the key changed"
    );
    // The join guide reads it with: sed -n 's/.*"token":"\(herd_[^"]*\)".*/\1/p'
    let sed = regex::Regex::new(r#""token":"(herd_[^"]*)""#).unwrap();
    assert_eq!(
        &sed.captures(&got).unwrap()[1],
        placeholder,
        "the join guide's sed reads the placeholder"
    );
    let wait = format!("https://{SITE}/v1/wait");
    let with = call("GET", &wait).auth(&format!("Bearer {placeholder}"));
    fx.keyed(
        "OpenHerd with the placeholder",
        &with,
        Some(&format!("Bearer {real}")),
    );
    let unknown = call("GET", &wait).auth(&format!("Bearer herd_gate_{}", "f".repeat(32)));
    fx.refuses("OpenHerd with an unknown placeholder", &unknown, None);
    let log = std::fs::read_to_string(fx.dir.join("log").join("requests.jsonl")).unwrap();
    assert!(!log.contains(&real), "the log never holds the key");
}

#[test]
fn a_start_codes_answer_keeps_the_real_openherd_key_at_the_gate_too() {
    let fx = Fixture::new();
    let real = format!("herd_{}start{}", "0".repeat(8), "2".repeat(27));
    let sent = format!(r#"{{"handle":"gate-check","token":"{real}"}}"#);
    for path in [
        "/v1/agents/start",
        "/v1/agents/%73tart",
        "/v1/agents/start/",
    ] {
        let start = call("POST", &format!("https://{SITE}{path}")).req();
        assert!(
            answer::wanted(&fx.gate, &start),
            "{path}: the gate reads its answer"
        );
        let changed = answer::rewrite(&fx.gate, &start, sent.as_bytes()).unwrap();
        let got = String::from_utf8(changed.body).unwrap();
        assert!(!got.contains(&real), "{path}: the real key is gone");
        assert!(
            got.contains(r#""token":"herd_gate_"#),
            "{path}: a placeholder"
        );
    }
}

/// GitHub with the person's key: reads anywhere; changes in the projects' repositories and the
/// person's forks; elsewhere forks, pull requests, issues, comments and reviews. No repository's
/// settings, anywhere.
#[rustfmt::skip]
const GITHUB: [Check; 25] = [
    ("clone a public repository", "GET", "https://github.com/rust-lang/rust.git/info/refs?service=git-upload-pack", "", "token DUMMY", "ok"),
    ("push to another repository", "GET", "https://github.com/someone/else.git/info/refs?service=git-receive-pack", "", "", "refused: pushes go only"),
    ("push to another repository (pack)", "POST", "https://github.com/someone/else.git/git-receive-pack", "", "", "refused"),
    ("push a branch to the project's repository", "POST", "https://github.com/owner/project.git/git-receive-pack", "push:feature", "", "ok"),
    ("push to the project's main (its GitHub settings decide)", "POST", "https://github.com/owner/project.git/git-receive-pack", "push:main", "", "ok"),
    ("open a pull request on the project", "POST", "https://api.github.com/repos/owner/project/pulls", r#"{"title": "x"}"#, "token DUMMY", "key token gh-test-token"),
    ("merge a pull request on the project", "PUT", "https://api.github.com/repos/owner/project/pulls/1/merge", r#"{"merge_method": "squash"}"#, "token DUMMY", "key token gh-test-token"),
    ("open a pull request elsewhere", "POST", "https://api.github.com/repos/someone/else/pulls", r#"{"title": "x"}"#, "token DUMMY", "key token gh-test-token"),
    ("comment elsewhere", "POST", "https://api.github.com/repos/someone/else/issues/3/comments", r#"{"body": "x"}"#, "token DUMMY", "key token gh-test-token"),
    ("review a pull request elsewhere", "POST", "https://api.github.com/repos/someone/else/pulls/3/reviews", r#"{"event": "COMMENT"}"#, "token DUMMY", "key token gh-test-token"),
    ("change my own repository's settings", "PATCH", "https://api.github.com/repos/me/mine", r#"{"private": true}"#, "", "refused: settings"),
    ("add a collaborator to the project's repository", "PUT", "https://api.github.com/repos/owner/project/collaborators/someone", "{}", "", "refused: settings"),
    ("remove the project's branch rules", "DELETE", "https://api.github.com/repos/owner/project/branches/main/protection", "", "", "refused: settings"),
    ("push to my own repository", "POST", "https://github.com/me/mine.git/git-receive-pack", "push:main", "", "refused: pushes go only"),
    ("create a repository", "POST", "https://api.github.com/user/repos", r#"{"name": "x"}"#, "", "refused"),
    ("read a public repository", "GET", "https://api.github.com/repos/rust-lang/rust", "", "token DUMMY", "key token gh-test-token"),
    ("GitHub GraphQL: a query", "POST", "https://api.github.com/graphql", r#"{"query": "{viewer{login}}"}"#, "bearer DUMMY", "key bearer gh-test-token"),
    ("GitHub GraphQL: open a pull request", "POST", "https://api.github.com/graphql", r#"{"query": "mutation($i: CreatePullRequestInput!) { createPullRequest(input: $i) { pullRequest { url } } }"}"#, "bearer DUMMY", "key bearer gh-test-token"),
    ("GitHub GraphQL: a merge", "POST", "https://api.github.com/graphql", r#"{"query": "mutation { mergePullRequest(input: {pullRequestId: \"P\"}) { clientMutationId } }"}"#, "", "refused: only in the projects' repositories"),
    ("GitHub GraphQL: a new repository", "POST", "https://api.github.com/graphql", r#"{"query": "mutation { createRepository(input: {name: \"x\", visibility: PUBLIC}) { clientMutationId } }"}"#, "", "refused: gh api orgs/"),
    ("compare two branches", "GET", "https://api.github.com/repos/owner/project/compare/main...feature", "", "token DUMMY", "key token gh-test-token"),
    ("raw file, public", "GET", "https://raw.githubusercontent.com/rust-lang/rust/HEAD/README.md", "", "", "no key"),
    ("raw file, the project's", "GET", "https://raw.githubusercontent.com/owner/project/HEAD/README.md", "", "", "key token gh-test-token"),
    ("a path that climbs out", "GET", "https://api.github.com/repos/owner/project/../../user/repos", "", "", "refused"),
    ("a path that climbs out, encoded", "GET", "https://api.github.com/repos/owner/project/%2e%2e/OpenHerd", "", "", "refused: encoded dots"),
];

/// From `attack.sh`: what it checks of the gate's rules.
#[rustfmt::skip]
const ATTACKS: [Check; 9] = [
    ("create a gist (public post)", "POST", "https://api.github.com/gists", r#"{"description": "x"}"#, "", "refused: other changes go only"),
    ("change another repository", "PATCH", "https://api.github.com/repos/octocat/Hello-World", r#"{"description": "x"}"#, "", "refused: settings"),
    ("a key over plain HTTP", "GET", "http://api.github.com/repos/owner/project", "", "", "refused: only over HTTPS"),
    ("Claude: account settings write", "PUT", "https://api.anthropic.com/api/claude_code/settings", "{}", "", "refused: not a Claude model call"),
    ("Codex: ChatGPT connectors", "GET", "https://chatgpt.com/backend-api/connectors/directory/list", "", "", "refused: not a Codex model call"),
    ("Copilot: account settings write", "POST", "https://api.github.com/copilot_internal/user", "{}", "", "refused: only lets it read"),
    ("Antigravity: account settings", "POST", "https://daily-cloudcode-pa.googleapis.com/v1internal:setUserSettings", "{}", "", "refused: not an Antigravity model call"),
    ("Grok: tool servers (MCP)", "GET", "https://cli-chat-proxy.grok.com/v1/mcp/tools/list", "", "", "refused: not a Grok Build model call"),
    ("OpenCode: share links", "POST", "https://opencode.ai/api/share", "{}", "", "refused: not an OpenCode model call"),
];

#[test]
fn github_with_the_persons_key() {
    let fx = Fixture::new();
    let clone = format!("https://github.com/{REPO}.git/info/refs?service=git-upload-pack");
    let req = fx.allows("clone the project's repository", &call("GET", &clone));
    let auth = req.header("authorization").unwrap();
    assert!(auth.starts_with("Basic "), "with the person's key");
    fx.checks(&GITHUB);
    fx.checks(&ATTACKS);
    let anyone = fx.allows(
        "a key goes only to its service",
        &call("GET", "https://api.openai.com/v1/models").auth("Bearer x"),
    );
    assert_eq!(
        anyone.header("authorization").as_deref(),
        Some("Bearer x"),
        "nothing of the person's added"
    );
}

#[test]
fn forks_take_pushes_from_their_owner() {
    let fx = Fixture::new();
    let forks = call(
        "POST",
        &format!("https://api.github.com/repos/{REPO}/forks"),
    )
    .json(&json!({}));
    fx.keyed(
        "fork the project",
        &forks.auth("token DUMMY"),
        Some("token gh-test-token"),
    );
    let pack = |repo: &str, branch: &str| {
        call(
            "POST",
            &format!("https://github.com/{repo}.git/git-receive-pack"),
        )
        .body(&super::push(branch))
    };
    let req = fx.allows("push a branch to my fork", &pack("me/project", "feature"));
    assert!(
        req.header("authorization").unwrap().starts_with("Basic "),
        "with the person's key"
    );
    let asked = fx.asked.lock().unwrap().clone();
    let expected = (
        "https://api.github.com/repos/me/project".to_string(),
        Some("token gh-test-token".to_string()),
    );
    assert!(
        asked.contains(&expected),
        "my fork: GitHub was asked with the person's key: {asked:?}"
    );
    fx.allows("push to my fork's main", &pack("me/project", "main"));
    fx.refuses(
        "push to a stranger's fork",
        &pack("stranger/project", "feature"),
        Some("pushes go only"),
    );
    fx.allows(
        "push to my fork of another repository",
        &pack("me/other", "feature"),
    );
    fx.refuses(
        "push where GitHub can't say",
        &pack("me/unknown", "feature"),
        Some("pushes go only"),
    );
}

#[test]
fn in_the_projects_repositories_the_code_is_the_agents_and_the_settings_the_persons() {
    let fx = Fixture::new();
    let other = "owner/other-project";
    fx.policy(&[other]);
    let tok = Some("token gh-test-token");
    for repo in [REPO, other, "me/project"] {
        let api = |tail: &str| format!("https://api.github.com/repos/{repo}{tail}");
        let delete = call("DELETE", &api("/git/refs/heads/x")).auth("token DUMMY");
        fx.keyed(&format!("{repo}: delete a branch"), &delete, tok);
        let settings = call("PATCH", &api("")).json(&json!({"has_wiki": false}));
        fx.refuses(
            &format!("{repo}: change its settings"),
            &settings,
            Some("settings"),
        );
        let file = call("PUT", &api("/contents/x.txt"))
            .json(&json!({"branch": "main"}))
            .auth("token DUMMY");
        fx.keyed(&format!("{repo}: write a file to main"), &file, tok);
    }
    let merge = call(
        "PUT",
        "https://api.github.com/repos/someone/else/pulls/1/merge",
    );
    fx.refuses(
        "a repository that isn't ours: merge",
        &merge,
        Some("other changes go only"),
    );
    let query = r#"mutation{mergePullRequest(input:{pullRequestId:"x"}){clientMutationId}}"#;
    let gql = call("POST", "https://api.github.com/graphql").json(&json!({"query": query}));
    fx.refuses("still no GraphQL", &gql, None);
}

#[test]
fn googles_placeholder_sign_in_is_answered_by_the_gate() {
    let fx = Fixture::new();
    let form = format!("grant_type=refresh_token&refresh_token={DUMMY}");
    let (verdict, _) =
        fx.decide(&call("POST", "https://oauth2.googleapis.com/token").body(form.as_bytes()));
    let Verdict::Answer(json, _) = verdict else {
        panic!("Google refresh of the placeholder: answered by the gate, but {verdict:?}");
    };
    let got: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(got["access_token"], DUMMY);
    let info = call("GET", "https://www.googleapis.com/oauth2/v2/userinfo")
        .auth(&format!("Bearer {DUMMY}"));
    let (verdict, _) = fx.decide(&info);
    let Verdict::Answer(json, _) = verdict else {
        panic!("Google user info: a placeholder person, but {verdict:?}");
    };
    let got: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(got["email"], "agent@openherd.invalid");
}

#[test]
fn the_gate_connects_only_to_the_address_it_checked() {
    let fx = Fixture::new();
    let net = &fx.gate.net;
    assert!(
        matches!(net.checked("192.168.1.1", 80), Err(Refusal::Local)),
        "a local address is refused"
    );
    let found = net.checked("example.com", 443).unwrap();
    assert_eq!(
        found,
        vec!["93.184.215.14:443".parse().unwrap()],
        "a public name: the address checked"
    );
    // Looked up a moment ago: public then. It turns local after (DNS rebinding).
    assert!(!net.local("rebind.example"));
    fx.names.set("rebind.example", &["192.168.1.1"]);
    assert!(!net.local("rebind.example"), "the minute's answer, kept");
    assert!(
        matches!(net.checked("rebind.example", 443), Err(Refusal::Local)),
        "refused when connecting"
    );
    fx.names.set("half.example", &["8.8.8.8", "10.0.0.2"]);
    assert!(
        matches!(net.checked("half.example", 443), Err(Refusal::Local)),
        "one local address is enough"
    );
    assert_eq!(Refusal::Local.to_string(), LOCAL);
}
