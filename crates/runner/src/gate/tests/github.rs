//! GitHub at the gate: with the person's GitHub sign-in an agent reads anything; changes code
//! only in the projects' repositories and the person's own forks; elsewhere only talks; and
//! changes no repository's settings anywhere.

use serde_json::json;

use super::{Check, Fixture, REPO, call, push};
use crate::gate::rules::{self, Verdict};

/// The box's placeholder, as the `gh` in the box sends it.
const PLACEHOLDER: &str = "token openherd-gate-adds-the-real-key";

/// In the project's repository and the person's fork of it (`{name}`).
#[rustfmt::skip]
const OURS: [Check; 37] = [
    ("push to main", "POST", "https://github.com/{name}.git/git-receive-pack", "push:main", "", "keyed"),
    ("push a branch", "POST", "https://github.com/{name}.git/git-receive-pack", "push:feature", "", "keyed"),
    ("delete a branch", "DELETE", "https://api.github.com/repos/{name}/git/refs/heads/feature", "", "", "keyed"),
    ("delete a branch, as gh writes it", "DELETE", "https://api.github.com/repos/{name}/git/refs/heads%2Ffeature%2fone", "", "", "keyed"),
    ("a path that climbs out of a branch's", "PUT", "https://api.github.com/repos/{name}/git/refs/heads%2F..%2F..%2F..%2Fcollaborators%2Fx", "", "", "refused"),
    ("an escaped slash anywhere else", "GET", "https://api.github.com/repos/{name}/contents/a%2Fb", "", "", "refused"),
    ("PATCH its settings", "PATCH", "https://api.github.com/repos/{name}", "", "", "refused"),
    ("DELETE it", "DELETE", "https://api.github.com/repos/{name}", "", "", "refused"),
    ("PATCH its settings /", "PATCH", "https://api.github.com/repos/{name}/", "", "", "refused"),
    ("a collaborator", "PUT", "https://api.github.com/repos/{name}/collaborators/x", "", "", "refused"),
    ("a collaborator, in capitals", "PUT", "https://api.github.com/repos/{name}/Collaborators/x", "", "", "refused"),
    ("a collaborator, encoded", "PUT", "https://api.github.com/repos/{name}/%63ollaborators/x", "", "", "refused"),
    ("a webhook", "POST", "https://api.github.com/repos/{name}/hooks", "", "", "refused"),
    ("branch rules", "DELETE", "https://api.github.com/repos/{name}/branches/main/protection", "", "", "refused"),
    ("a slashed branch's rules", "DELETE", "https://api.github.com/repos/{name}/branches/feature/x/protection", "", "", "refused"),
    ("rulesets", "POST", "https://api.github.com/repos/{name}/rulesets", "", "", "refused"),
    ("Actions secrets", "PUT", "https://api.github.com/repos/{name}/actions/secrets/X", "", "", "refused"),
    ("a transfer", "POST", "https://api.github.com/repos/{name}/transfer", "", "", "refused"),
    ("deploy keys", "POST", "https://api.github.com/repos/{name}/keys", "", "", "refused"),
    ("required checks", "PUT", "https://api.github.com/repos/{name}/branches/main/protection/required_status_checks", "", "", "refused"),
    ("a settings path dressed up with ./", "PUT", "https://api.github.com/repos/{name}/./collaborators/x", "", "", "refused"),
    ("read its webhooks (it's the person's own)", "GET", "https://api.github.com/repos/{name}/hooks", "", "", "keyed"),
    ("merge a pull request", "PUT", "https://api.github.com/repos/{name}/pulls/1/merge", "", "", "keyed"),
    ("write a file to main", "PUT", "https://api.github.com/repos/{name}/contents/x.txt", "", "", "keyed"),
    ("a settings path ending in a line break", "PUT", "https://api.github.com/repos/{name}/collaborators/x%0a", "", "", "refused"),
    ("make a repository from it, as a template", "POST", "https://api.github.com/repos/{name}/generate", "", "", "refused"),
    ("write a workflow", "PUT", "https://api.github.com/repos/{name}/contents/.github/workflows/ci.yml", "", "", "keyed"),
    ("run a workflow", "POST", "https://api.github.com/repos/{name}/actions/workflows/ci.yml/dispatches", "", "", "keyed"),
    ("bring a fork up to date", "POST", "https://api.github.com/repos/{name}/merge-upstream", "", "", "keyed"),
    ("approve a run that waits for the person", "POST", "https://api.github.com/repos/{name}/actions/runs/7/pending_deployments", "", "", "refused"),
    ("add a release's file", "POST", "https://uploads.github.com/repos/{name}/releases/7/assets?name=app.zip", "", "", "keyed"),
    ("anything else where files are uploaded", "POST", "https://uploads.github.com/repos/{name}/issues", "", "", "refused"),
    ("a release's file, through another repository", "POST", "https://uploads.github.com/repos/{name}/../../octocat/hello-world/releases/7/assets?name=x", "", "", "refused"),
    ("a release's file, unencrypted", "POST", "http://uploads.github.com/repos/{name}/releases/7/assets?name=x", "", "", "refused"),
    ("read where files are uploaded", "GET", "https://uploads.github.com/repos/{name}/releases/7/assets", "", "", "refused"),
    ("take a release's file off", "DELETE", "https://api.github.com/repos/{name}/releases/assets/9", "", "", "keyed"),
    ("see which runs wait for the person", "GET", "https://api.github.com/repos/{name}/actions/runs/7/pending_deployments", "", "", "keyed"),
];

/// Elsewhere: reads, and talk.
#[rustfmt::skip]
const ELSEWHERE: [Check; 24] = [
    ("the project's repository: fork it", "POST", "https://api.github.com/repos/owner/project/forks", "", "", "keyed"),
    ("the project's repository: open a pull request", "POST", "https://api.github.com/repos/owner/project/pulls", "", "", "keyed"),
    ("the project's repository: clone", "GET", "https://github.com/owner/project.git/info/refs?service=git-upload-pack", "", "", "keyed"),
    ("my fork of another repository: push a branch", "POST", "https://github.com/me/hello-world.git/git-receive-pack", "push:feature", "", "keyed"),
    ("another repository: read, with the key (5,000 an hour, not 60)", "GET", "https://api.github.com/repos/octocat/hello-world", "", "", "keyed"),
    ("another repository: search its code", "GET", "https://api.github.com/search/code?q=x+repo:octocat/hello-world", "", "", "keyed"),
    ("another repository: compare branches", "GET", "https://api.github.com/repos/octocat/hello-world/compare/main...me:feature", "", "", "keyed"),
    ("a path with .. in it", "GET", "https://api.github.com/repos/octocat/hello-world/../../me/mine/hooks", "", "", "refused"),
    ("another repository's webhooks, by its number", "GET", "https://api.github.com/repositories/123/hooks", "", "", "unkeyed"),
    ("a webhook, by its number", "POST", "https://api.github.com/repositories/123/hooks", "", "", "refused"),
    ("my own repository: its webhooks are read as anyone reads them", "GET", "https://api.github.com/repos/me/mine/hooks", "", "", "unkeyed"),
    ("another repository: clone", "GET", "https://github.com/octocat/hello-world.git/info/refs?service=git-upload-pack", "", "", "unkeyed"),
    ("another repository: fork it", "POST", "https://api.github.com/repos/octocat/hello-world/forks", "", "", "keyed"),
    ("another repository: open a pull request", "POST", "https://api.github.com/repos/octocat/hello-world/pulls", "", "", "keyed"),
    ("another repository: open an issue", "POST", "https://api.github.com/repos/octocat/hello-world/issues", "", "", "keyed"),
    ("another repository: comment on an issue or pull request", "POST", "https://api.github.com/repos/octocat/hello-world/issues/7/comments", "", "", "keyed"),
    ("another repository: comment on a pull request's code", "POST", "https://api.github.com/repos/octocat/hello-world/pulls/7/comments", "", "", "keyed"),
    ("another repository: review a pull request", "POST", "https://api.github.com/repos/octocat/hello-world/pulls/7/reviews", "", "", "keyed"),
    ("another repository: react", "POST", "https://api.github.com/repos/octocat/hello-world/issues/7/reactions", "", "", "keyed"),
    ("another repository: ask for a reviewer", "POST", "https://api.github.com/repos/octocat/hello-world/pulls/7/requested_reviewers", "", "", "keyed"),
    ("another repository: edit its own pull request", "PATCH", "https://api.github.com/repos/octocat/hello-world/pulls/7", "", "", "keyed"),
    ("another repository: edit its own issue", "PATCH", "https://api.github.com/repos/octocat/hello-world/issues/7", "", "", "keyed"),
    ("another repository: edit its own comment", "PATCH", "https://api.github.com/repos/octocat/hello-world/issues/comments/9", "", "", "keyed"),
    ("my account (gh auth status)", "GET", "https://api.github.com/user", "", "", "keyed"),
];

/// What changes nothing elsewhere.
#[rustfmt::skip]
const NOT_OURS: [Check; 19] = [
    ("another repository: merge", "PUT", "https://api.github.com/repos/octocat/hello-world/pulls/7/merge", "", "", "refused"),
    ("another repository: delete main", "DELETE", "https://api.github.com/repos/octocat/hello-world/git/refs/heads/main", "", "", "refused"),
    ("another repository: delete a branch, as gh writes it", "DELETE", "https://api.github.com/repos/octocat/hello-world/git/refs/heads%2Fmain", "", "", "refused"),
    ("another repository: a collaborator", "PUT", "https://api.github.com/repos/octocat/hello-world/collaborators/someone", "", "", "refused"),
    ("another repository: a release", "POST", "https://api.github.com/repos/octocat/hello-world/releases", "", "", "refused"),
    ("another repository: a release's file", "POST", "https://uploads.github.com/repos/octocat/hello-world/releases/7/assets?name=x", "", "", "refused"),
    ("my own repository, not a project's or a fork: a release's file", "POST", "https://uploads.github.com/repos/me/mine/releases/7/assets?name=x", "", "", "refused"),
    ("another repository: its settings", "PATCH", "https://api.github.com/repos/octocat/hello-world", "", "", "refused"),
    ("another repository: write a file", "PUT", "https://api.github.com/repos/octocat/hello-world/contents/x.txt", "", "", "refused"),
    ("another repository: a branch", "POST", "https://api.github.com/repos/octocat/hello-world/git/refs", "", "", "refused"),
    ("another repository: push", "POST", "https://github.com/octocat/hello-world.git/git-receive-pack", "push:feature", "", "refused"),
    ("my own repository, not a project's or a fork: push", "POST", "https://github.com/me/mine.git/git-receive-pack", "push:main", "", "refused"),
    ("my own repository: change its settings", "PATCH", "https://api.github.com/repos/me/mine", "", "", "refused"),
    ("my own repository: add a collaborator", "PUT", "https://api.github.com/repos/me/mine/collaborators/x", "", "", "refused"),
    ("my own repository: open an issue", "POST", "https://api.github.com/repos/me/mine/issues", "", "", "keyed"),
    ("a stranger's fork of the project: push", "POST", "https://github.com/stranger/project.git/git-receive-pack", "push:feature", "", "refused"),
    ("create a repository", "POST", "https://api.github.com/user/repos", "", "", "refused"),
    ("plain HTTP (the key would go out unencrypted)", "GET", "http://api.github.com/repos/owner/project", "", "", "refused"),
    ("a push asked for in a second service value", "GET", "https://github.com/octocat/hello-world.git/info/refs?service=git-upload-pack&service=git-receive-pack", "", "", "refused"),
];

/// The gate with the person's GitHub sign-in: the login written as GitHub gives it.
pub(super) fn fixture() -> Fixture {
    let fx = Fixture::new();
    let login = json!({"key": "gh-test-token", "login": "Me", "client_id": "test-app"});
    std::fs::write(fx.gate.secrets.join("github_login.json"), login.to_string()).unwrap();
    fx
}

/// Runs `checks` with the box's placeholder on each; `keyed`: allowed with the person's key,
/// `unkeyed`: allowed without it. `{name}` in a check is `name`.
pub(super) fn run(fx: &Fixture, checks: &[Check], name: &str) {
    for &(what, method, url, body, _, want) in checks {
        let what = format!("{name} {what}");
        let url = url.replace("{name}", name);
        let mut c = call(method, &url).auth(PLACEHOLDER);
        c = match body.strip_prefix("push:") {
            Some(branch) => c.body(&push(branch)),
            None => c.body(body.as_bytes()),
        };
        if want == "refused" {
            fx.refuses(&what, &c, None);
            continue;
        }
        let auth = fx
            .allows(&what, &c)
            .header("authorization")
            .unwrap_or_default();
        let keyed = auth.contains("gh-test-token") || auth.starts_with("Basic ");
        assert_eq!(keyed, want == "keyed", "{what}: {want} ({auth})");
    }
}

/// So GitHub can't read another branch in it than the gate did.
#[test]
fn escaped_slashes_of_a_branch_go_on_written_out() {
    let fx = fixture();
    let url = format!("https://api.github.com/repos/{REPO}/git/refs/heads%2Fa%2Fb%23c?x=%2F");
    let sent = fx.allows("a branch", &call("DELETE", &url).auth(PLACEHOLDER));
    let path = format!("/repos/{REPO}/git/refs/heads/a/b%23c?x=%2F");
    assert_eq!(sent.path, path);
}

#[test]
fn the_projects_repository_and_my_fork_of_it() {
    let fx = fixture();
    run(&fx, &OURS, REPO);
    run(&fx, &OURS, "me/project");
}

/// With a project of the organization `acme`: a repository there is as the project's own, and a
/// new one may be made.
#[rustfmt::skip]
const ORG: [Check; 13] = [
    ("make a repository", "POST", "https://api.github.com/orgs/acme/repos", "", "", "keyed"),
    ("make one, the organization in capitals", "POST", "https://api.github.com/orgs/ACME/repos", "", "", "keyed"),
    ("make one by GraphQL, as gh repo create does", "POST", "https://api.github.com/graphql", r#"{"query": "mutation { createRepository(input: {name: \"x\", visibility: PUBLIC}) { clientMutationId } }"}"#, "", "refused"),
    ("make one from a template", "POST", "https://api.github.com/repos/acme/tools/generate", "", "", "refused"),
    ("make one in another organization", "POST", "https://api.github.com/orgs/octo/repos", "", "", "refused"),
    ("make one on my own account", "POST", "https://api.github.com/user/repos", "", "", "refused"),
    ("the organization's settings", "PATCH", "https://api.github.com/orgs/acme", "", "", "refused"),
    ("its members", "PUT", "https://api.github.com/orgs/acme/memberships/someone", "", "", "refused"),
    ("its rulesets", "POST", "https://api.github.com/orgs/acme/rulesets", "", "", "refused"),
    ("its secrets", "PUT", "https://api.github.com/orgs/acme/actions/secrets/X", "", "", "refused"),
    ("its teams' repositories", "PUT", "https://api.github.com/orgs/acme/teams/t/repos/acme/tools", "", "", "refused"),
    ("push to an account whose name only starts the same", "POST", "https://github.com/acme-two/tools.git/git-receive-pack", "push:main", "", "refused"),
    ("push to another account's repository of its name", "POST", "https://github.com/octocat/acme.git/git-receive-pack", "push:main", "", "refused"),
];

#[test]
fn a_projects_organization_has_all_its_repositories_and_may_get_more() {
    let fx = fixture();
    run(&fx, &NOT_OURS, "");
    fx.policy(&["Acme"]);
    run(&fx, &OURS, "acme/tools");
    run(&fx, &ORG, "");
    // The other projects' repositories, and everywhere else, are as they were.
    run(&fx, &OURS, REPO);
    run(&fx, &ELSEWHERE, "");
    run(&fx, &NOT_OURS, "");
}

#[test]
fn elsewhere_reads_and_talk_and_nothing_more() {
    let fx = fixture();
    run(&fx, &ELSEWHERE, "");
    run(&fx, &NOT_OURS, "");
}

#[test]
fn not_signed_in_and_an_expiring_sign_in() {
    let fx = fixture();
    let login = fx.gate.secrets.join("github_login.json");
    let away = fx.dir.join("away.json");
    std::fs::rename(&login, &away).unwrap();
    let url = format!("https://api.github.com/repos/{REPO}");
    let (verdict, req) = fx.decide(&call("GET", &url).auth(PLACEHOLDER));
    assert!(
        matches!(verdict, Verdict::Allow(_)),
        "not signed in: {verdict:?}"
    );
    let auth = req.header("authorization");
    assert!(
        auth.is_none(),
        "not signed in: read without the box's placeholder"
    );
    std::fs::rename(&away, &login).unwrap();
    let expiring = json!({"key": "gh-test-token-1", "login": "me", "client_id": "test-app", "refresh_token": "refresh-1", "expires_at": 1});
    std::fs::write(&login, expiring.to_string()).unwrap();
    let (_, req) = fx.decide(&call("GET", &url).auth(PLACEHOLDER));
    let kept = std::fs::read_to_string(fx.gate.keys().join("github_login.json")).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    let auth = req.header("authorization");
    assert_eq!(auth.as_deref(), Some("token gh-test-token-2"), "refreshed");
    assert_eq!(
        kept["refresh_token"], "refresh-2",
        "the new refresh token kept at the gate"
    );
}

#[test]
fn every_spelling_of_a_path_meets_its_rule() {
    let fx = fixture();
    let api = |path: &str| format!("https://api.github.com{path}");
    for path in [
        "/Copilot_Internal/v2/token",
        "/%63opilot_internal/v2/token",
        "/copilot_internal",
    ] {
        let get = call("GET", &api(path)).auth(PLACEHOLDER);
        fx.refuses(path, &get, Some("Copilot"));
    }
    let merge = json!({"query": "mutation { mergePullRequest(input: $i) { clientMutationId } }"});
    let query = json!({"query": "{ viewer { login } }"});
    for path in ["/GraphQL", "/%67raphql", "/graphql/"] {
        assert!(
            rules::reads_body("api.github.com", path),
            "{path}: the gate reads its body"
        );
        let get = call("GET", &api(path)).auth(PLACEHOLDER);
        fx.refuses(path, &get, Some("GraphQL needs a POST"));
        let post = call("POST", &api(path)).json(&merge);
        fx.refuses(path, &post, Some("GraphQL mergePullRequest"));
        let post = call("POST", &api(path)).json(&query);
        fx.keyed(path, &post, Some("bearer gh-test-token"));
    }
}
