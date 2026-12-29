//! GraphQL's changes to a pull request in the projects' repositories and the person's forks: its
//! merge, now, once its checks pass or by a merge queue, and its review threads resolved. Each
//! names its pull request or thread by GitHub's id, never by the repository, so the gate asks
//! GitHub which repository that is. What a merge needs stays the repository's to say.

use serde_json::{Value, json};

use super::github;
use super::graphql::tokens;
use crate::gate::json::Json;
use crate::gate::state::Gate;

/// Each change, and the field of its `input` that holds the id of the pull request or thread.
const CHANGES: [(&str, &str); 7] = [
    ("mergePullRequest", "pullRequestId"),
    ("enablePullRequestAutoMerge", "pullRequestId"),
    ("disablePullRequestAutoMerge", "pullRequestId"),
    ("enqueuePullRequest", "pullRequestId"),
    ("dequeuePullRequest", "id"),
    ("resolveReviewThread", "threadId"),
    ("unresolveReviewThread", "threadId"),
];

/// What the gate asks GitHub: the repository of a pull request or a review thread.
const WHOSE: &str = "query($id: ID!) { node(id: $id) { ... on PullRequest { repository { nameWithOwner } } ... on PullRequestReviewThread { repository { nameWithOwner } } } }";

/// The `input` field that holds the id of what `mutation` changes; None if it changes no pull
/// request or thread.
pub(crate) fn id_field(mutation: &str) -> Option<&'static str> {
    CHANGES
        .iter()
        .find(|(name, _)| *name == mutation)
        .map(|(_, field)| *field)
}

/// Lets `mutation`, the only one in `query`, change the pull request or thread whose id its
/// input's `field` holds, where that's in one of the projects' repositories or the person's
/// forks. Blocks: GitHub asked.
///
/// # Errors
/// Why it may not: another repository's, or none the gate can tell.
pub(crate) fn check(
    gate: &Gate,
    token: &str,
    body: &Json,
    (query, mutation, field): (&str, &str, &str),
) -> Result<(), String> {
    let Some(id) = target(query, body.get("variables"), mutation, field) else {
        return Err(format!(
            "GraphQL {mutation}: the gate reads whose it is from `{field}` in its `input`, given once, as `gh` sends it"
        ));
    };
    let auth = format!("bearer {token}");
    let asked = json!({"query": WHOSE, "variables": {"id": id}});
    let answer = gate
        .outside
        .post_json(
            "https://api.github.com/graphql",
            &[("Authorization", &auth)],
            &asked,
        )
        .map_err(|_| {
            format!("GraphQL {mutation}: GitHub didn't say which repository this is in; try again")
        })?;
    let repo = answer
        .pointer("/data/node/repository/nameWithOwner")
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    if github::ours(gate, repo.as_deref()) {
        return Ok(());
    }
    Err(format!(
        "GraphQL {mutation}: only in {}",
        gate.policy.get().shown()
    ))
}

/// The id `mutation` is given in its input's `field`: written out in the query, or in a variable
/// that holds it or the whole input. None unless it's there exactly once and as a plain string,
/// made of what GitHub makes its ids of, so GitHub can't read another than the gate did.
fn target(query: &str, variables: Option<&Json>, mutation: &str, field: &str) -> Option<String> {
    let id = written(query, variables, mutation, field)?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-=+/".contains(c);
    id.chars().all(plain).then_some(id)
}

/// The id as it's written there.
fn written(query: &str, variables: Option<&Json>, mutation: &str, field: &str) -> Option<String> {
    let mut tokens = tokens(query)?;
    // A comma may stand anywhere, and means nothing.
    tokens.retain(|t| *t != ",");
    let at = only((0..tokens.len()).filter(|i| tokens[*i] == mutation))?;
    let variable = |name: &str| variables.and_then(|all| all.get(name));
    let input = match tokens.get(at + 1..)? {
        ["(", "input", ":", "$", name, ")", ..] => {
            return Some(variable(name)?.get(field)?.as_str()?.to_string());
        }
        ["(", "input", ":", rest @ ..] if rest.first() == Some(&"{") => rest,
        _ => return None,
    };
    let mut depth = 0;
    let mut found = Vec::new();
    for (i, token) in input.iter().enumerate() {
        match *token {
            "{" => depth += 1,
            "}" => depth -= 1,
            name if depth == 1 && name == field && input.get(i + 1) == Some(&":") => {
                found.push(i + 2);
            }
            _ => {}
        }
        if depth == 0 {
            // Nothing but the one argument.
            (input.get(i + 1) == Some(&")")).then_some(())?;
            break;
        }
    }
    let at = only(found.into_iter())?;
    match input.get(at..)? {
        ["$", name, ..] => variable(name)?.as_str().map(str::to_string),
        // A plain string has JSON's escapes; a block string (`"""…"""`) is no JSON.
        [text, ..] if text.starts_with('"') => serde_json::from_str(text).ok(),
        _ => None,
    }
}

/// The one thing in `all`; None if there's none, or more.
fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let one = all.next()?;
    all.next().is_none().then_some(one)
}
