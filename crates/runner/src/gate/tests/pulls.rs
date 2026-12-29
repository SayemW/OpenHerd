//! A pull request's merge, its queue, its branch and its threads, by GraphQL: only where GitHub
//! says it's in a project's repository or the person's fork, however the request is written.

use serde_json::{Value, json};

use super::github::fixture;
use super::{Fixture, call};

const GRAPHQL: &str = "https://api.github.com/graphql";

/// What the gate says of another repository's.
const ONLY: &str = "only in the projects' repositories";

/// What GitHub says of a pull request or thread, by its id.
pub(super) fn whose(asked: &Value) -> Result<Value, String> {
    let repo = match asked["variables"]["id"].as_str() {
        Some("PR_project" | "PRRT_project") => "Owner/Project",
        Some("PR_fork") => "me/project",
        Some("PR_mine") => "me/mine",
        Some("PR_other" | "PRRT_other") => "octocat/hello-world",
        Some("PR_silent") => return Err("no answer in time".into()),
        // An issue, say: GitHub knows it, and it's neither.
        Some("I_project") => return Ok(json!({"data": {"node": {}}})),
        _ => {
            return Ok(
                json!({"data": {"node": null}, "errors": [{"type": "NOT_FOUND", "path": ["node"]}]}),
            );
        }
    };
    Ok(json!({"data": {"node": {"repository": {"nameWithOwner": repo}}}}))
}

/// The repository the branch of each repository's pull request of this number is from.
pub(super) fn branch(url: &str) -> Option<Value> {
    let (_, number) = url.split_once("/pulls/")?;
    let from = match number {
        "1" => "Owner/Project",
        "2" => "me/project",
        // A fork's pull request may be from a branch of what it's a fork of.
        "3" => "octocat/hello-world",
        "4" => "stranger/project",
        // The branch's repository is gone.
        "5" => return Some(json!({"head": {"repo": null}})),
        _ => return None,
    };
    Some(json!({"head": {"repo": {"full_name": from}}}))
}

fn post(query: &str, variables: &Value) -> super::Call {
    call("POST", GRAPHQL)
        .json(&json!({"query": query, "variables": variables}))
        .auth("token openherd-gate-adds-the-real-key")
}

/// How `gh` sends a change: its whole input in a variable.
fn gh(mutation: &str, input: &Value) -> super::Call {
    let query = format!(
        "mutation Change($input: Input!) {{ {mutation}(input: $input) {{ clientMutationId }} }}"
    );
    post(&query, &json!({"input": input}))
}

fn keyed(fx: &Fixture, what: &str, call: &super::Call) {
    let auth = fx.allows(what, call).header("authorization");
    assert_eq!(auth.as_deref(), Some("bearer gh-test-token"), "{what}");
}

#[test]
fn every_change_only_where_github_says_its_the_persons() {
    let fx = fixture();
    for (mutation, field) in [
        ("mergePullRequest", "pullRequestId"),
        ("enablePullRequestAutoMerge", "pullRequestId"),
        ("disablePullRequestAutoMerge", "pullRequestId"),
        ("enqueuePullRequest", "pullRequestId"),
        ("dequeuePullRequest", "id"),
        ("resolveReviewThread", "threadId"),
        ("unresolveReviewThread", "threadId"),
    ] {
        let send = |id: &str| gh(mutation, &json!({field: id}));
        for id in ["PR_project", "PRRT_project", "PR_fork"] {
            keyed(&fx, &format!("{mutation} {id}"), &send(id));
        }
        for id in ["PR_other", "PRRT_other", "PR_mine"] {
            fx.refuses(&format!("{mutation} {id}"), &send(id), Some(ONLY));
        }
        for id in ["PR_unknown", "I_project", ""] {
            fx.refuses(&format!("{mutation} {id}"), &send(id), Some(ONLY));
        }
        fx.refuses(mutation, &send("PR_silent"), Some("GitHub didn't say"));
    }
}

/// The base merged into it changes the branch's repository, not the pull request's.
#[test]
fn a_branch_is_brought_up_to_date_only_where_the_branch_is_the_persons() {
    let fx = fixture();
    for repo in ["owner/project", "me/hello-world"] {
        let put = |number: &str| {
            let url = format!("https://api.github.com/repos/{repo}/pulls/{number}/update-branch");
            call("PUT", &url).auth("token openherd-gate-adds-the-real-key")
        };
        for number in ["1", "2"] {
            let auth = fx.allows(number, &put(number)).header("authorization");
            assert_eq!(auth.as_deref(), Some("token gh-test-token"), "{number}");
        }
        for number in ["3", "4", "5", "6", "x", "1%0a", "1/", "+3", "3/"] {
            fx.refuses(number, &put(number), None);
        }
    }
}

#[test]
fn an_id_is_read_wherever_a_client_may_write_it() {
    let fx = fixture();
    let none = json!({});
    for (what, query, variables) in [
        (
            "in the query",
            r#"mutation { resolveReviewThread(input: {threadId: "PRRT_project"}) { thread { isResolved } } }"#,
            none.clone(),
        ),
        (
            "in the query, among other fields, with commas",
            r#"mutation { mergePullRequest(input: {commitBody: "pullRequestId: \"x\" } )", mergeMethod: SQUASH, pullRequestId: "PR_project"}) { clientMutationId } }"#,
            none,
        ),
        (
            "in a variable of its own",
            "mutation($t: ID!) { resolveReviewThread(input: {threadId: $t}) { thread { id } } }",
            json!({"t": "PRRT_project"}),
        ),
        (
            "under another name, after a comment",
            "mutation($t: ID!) { # threadId: \"PRRT_other\"\n done: resolveReviewThread(input: {threadId: $t}) { thread { id } } }",
            json!({"t": "PRRT_project"}),
        ),
    ] {
        keyed(&fx, what, &post(query, &variables));
        let other = |text: &str| {
            text.replace("PRRT_project", "PRRT_other")
                .replace("PR_project", "PR_other")
        };
        let variables: Value = serde_json::from_str(&other(&variables.to_string())).unwrap();
        let call = post(&other(query), &variables);
        fx.refuses(what, &call, Some(ONLY));
    }
}

/// Each names the project's pull request somewhere (`$i`'s id and `$ours` are its), and might have
/// GitHub change another.
#[rustfmt::skip]
const COULD_BE_ANOTHER: [(&str, &str); 17] = [
    ("two changes", "mutation { mergePullRequest(input: $i) { clientMutationId } b: mergePullRequest(input: $j) { clientMutationId } }"),
    ("a change beside talk", "mutation { mergePullRequest(input: $i) { clientMutationId } addComment(input: $j) { clientMutationId } }"),
    ("a change beside another kind", "mutation { mergePullRequest(input: $i) { clientMutationId } createCommitOnBranch(input: $j) { clientMutationId } }"),
    ("changes in two mutations", "mutation A { mergePullRequest(input: $i) { clientMutationId } } mutation B { dequeuePullRequest(input: $j) { clientMutationId } }"),
    ("its name twice", "query A { mergePullRequest(input: $i) { x } } mutation B { mergePullRequest(input: $j) { clientMutationId } }"),
    ("the id twice", r#"mutation { mergePullRequest(input: {pullRequestId: "PR_project", pullRequestId: "PR_other"}) { clientMutationId } }"#),
    ("the id twice, a comma after its name", r#"mutation { mergePullRequest(input: {pullRequestId,: "PR_other", pullRequestId: "PR_project"}) { clientMutationId } }"#),
    ("an id with an escape", r#"mutation { mergePullRequest(input: {pullRequestId: "PR_project\n"}) { clientMutationId } }"#),
    ("the id in an object GitHub takes for a comment", "mutation { mergePullRequest(input: { #\r pullRequestId: \"PR_project\", x: {\n pullRequestId: \"PR_other\" #\r }\n }) { clientMutationId } }"),
    ("the id in an object inside", r#"mutation { mergePullRequest(input: {x: {pullRequestId: "PR_project"}}) { clientMutationId } }"#),
    ("a second argument", r#"mutation { mergePullRequest(input: {pullRequestId: "PR_project"}, input: $j) { clientMutationId } }"#),
    ("another argument first", "mutation { mergePullRequest(x: $ours, input: $j) { clientMutationId } }"),
    ("a block string", r#"mutation { mergePullRequest(input: {pullRequestId: """PR_project"""}) { clientMutationId } }"#),
    ("a number", "mutation { mergePullRequest(input: {pullRequestId: 7}) { clientMutationId } }"),
    ("a variable's default", r#"mutation($k: ID = "PR_other") { mergePullRequest(input: {pullRequestId: $k}) { clientMutationId } }"#),
    ("an input's default", r#"mutation($k: I = {pullRequestId: "PR_other"}) { mergePullRequest(input: $k) { clientMutationId } }"#),
    ("an input that isn't there", "mutation { mergePullRequest(input: $j) { clientMutationId } }"),
];

#[test]
fn a_change_whose_id_could_be_another_is_refused_unasked() {
    let fx = fixture();
    let ours = json!({"i": {"pullRequestId": "PR_project"}, "ours": "PR_project"});
    for (what, query) in COULD_BE_ANOTHER {
        fx.refuses(what, &post(query, &ours), Some("GraphQL"));
    }
    let merge = "mutation { mergePullRequest(input: $i) { clientMutationId } }";
    for (what, variables) in [
        // GitHub reads these too.
        ("variables in a string", json!(ours.to_string())),
        (
            "an id in a list",
            json!({"i": {"pullRequestId": ["PR_project"]}}),
        ),
        (
            "an input in a list",
            json!({"i": [{"pullRequestId": "PR_project"}]}),
        ),
        ("no id", json!({"i": {"pullRequestId": null}})),
    ] {
        fx.refuses(what, &post(merge, &variables), Some("GraphQL"));
    }
    let twice = br#"{"query": "mutation { mergePullRequest(input: $i) { x } }", "variables": {"i": {"pullRequestId": "PR_other", "pullRequestId": "PR_project"}}}"#;
    fx.refuses(
        "an id twice in the variables",
        &call("POST", GRAPHQL).body(twice),
        None,
    );
    let asked = fx.asked.lock().unwrap();
    assert!(asked.is_empty(), "GitHub was asked: {asked:?}");
}
