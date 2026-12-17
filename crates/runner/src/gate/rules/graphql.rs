//! GitHub's GraphQL (most `gh` commands): any query, and the mutations that are talk (pull
//! requests, issues, comments, reviews, reactions). A merge or a commit goes by REST, where the
//! gate knows the repository. A document is read just enough: its strings and comments are
//! skipped, then its words and punctuation.

use super::github::TALK_ONLY;
use super::{Req, Verdict, allow, refuse};
use crate::gate::json;
use crate::gate::state::Gate;

/// The mutations that are talk.
const TALK_MUTATIONS: [&str; 24] = [
    "createPullRequest",
    "updatePullRequest",
    "closePullRequest",
    "reopenPullRequest",
    "markPullRequestReadyForReview",
    "convertPullRequestToDraft",
    "requestReviews",
    "addPullRequestReview",
    "submitPullRequestReview",
    "addPullRequestReviewComment",
    "addPullRequestReviewThread",
    "addPullRequestReviewThreadReply",
    "createIssue",
    "updateIssue",
    "closeIssue",
    "reopenIssue",
    "addComment",
    "updateIssueComment",
    "addReaction",
    "removeReaction",
    "addLabelsToLabelable",
    "removeLabelsFromLabelable",
    "addAssigneesToAssignable",
    "removeAssigneesFromAssignable",
];

/// What a repository's settings hold, read by GraphQL.
const SECRET_FIELDS: [&str; 2] = ["vulnerabilityAlerts", "deployKeys"];

const UNREAD: &str = "the gate reads only plain GraphQL queries and mutations";

/// A GraphQL request: a POST with the person's sign-in, a document the gate can read, and no
/// mutation but talk.
pub(crate) fn check(gate: &Gate, req: &mut Req) -> Verdict {
    let token = gate.github_key();
    let Some(token) = token.filter(|_| req.method == "POST") else {
        return refuse("GitHub GraphQL needs a POST and your person's GitHub sign-in");
    };
    let query = json::strict(&req.body).and_then(|body| {
        body.get("query")
            .and_then(|q| q.as_str().map(str::to_string))
    });
    let Some(query) = query else {
        return refuse(UNREAD);
    };
    let Some(fields) = mutations(&query) else {
        return refuse(UNREAD);
    };
    if words(&query).iter().any(|w| SECRET_FIELDS.contains(w)) {
        return refuse("a repository's settings stay your person's");
    }
    if let Some(field) = fields
        .iter()
        .find(|f| !TALK_MUTATIONS.contains(&f.as_str()))
    {
        return Verdict::Refuse(format!(
            "GraphQL {field}: {TALK_ONLY}. Merges, commits and other changes go by REST, to {}: e.g. gh api -X PUT repos/OWNER/NAME/pulls/N/merge",
            gate.policy.get().shown()
        ));
    }
    req.set_header("authorization", &format!("bearer {token}"));
    allow("GitHub GraphQL")
}

/// The document's words and punctuation, its strings and comments left out.
pub(crate) fn words(query: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = query[at..].chars().next() {
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        let (len, skipped) = token(&query[at..]);
        if !skipped {
            out.push(&query[at..at + len]);
        }
        at += len;
    }
    out
}

/// The length of the token `rest` starts with, and whether it's a string or a comment.
fn token(rest: &str) -> (usize, bool) {
    if rest.starts_with("\"\"\"")
        && let Some(len) = block_string(rest)
    {
        return (len, true);
    }
    if rest.starts_with('"')
        && let Some(len) = string(rest)
    {
        return (len, true);
    }
    if rest.starts_with('#') {
        // A comment ends at a line's end: `\n` or `\r`, as GraphQL reads it.
        return (rest.find(['\n', '\r']).unwrap_or(rest.len()), true);
    }
    if rest.starts_with("...") {
        return (3, false);
    }
    let first = rest.chars().next().unwrap_or(' ');
    if first.is_ascii_alphabetic() || first == '_' {
        let len = rest
            .char_indices()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
            .map_or(rest.len(), |(i, _)| i);
        return (len, false);
    }
    (first.len_utf8(), false)
}

/// The length of the block string (`"""…"""`) `rest` starts with; None if it doesn't end.
fn block_string(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(3);
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            chars.next()?;
        } else if rest[i..].starts_with("\"\"\"") {
            return Some(i + 3);
        }
    }
    None
}

/// The length of the string (`"…"`, on one line) `rest` starts with; None if it doesn't end.
fn string(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next()?;
            }
            '"' => return Some(i + 1),
            '\n' => return None,
            _ => {}
        }
    }
    None
}

/// The root fields of every mutation in a document; None for a subscription, a fragment at a
/// mutation's root, or a document it can't read.
pub(crate) fn mutations(query: &str) -> Option<Vec<String>> {
    let tokens = words(query);
    let mut fields = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let kind = if tokens[i] == "{" { "query" } else { tokens[i] };
        if !matches!(kind, "query" | "mutation" | "subscription" | "fragment") {
            return None;
        }
        i = skip_to_selection(&tokens, i)?;
        if kind == "subscription" {
            return None;
        }
        let (next, roots) = selection(&tokens, i);
        i = next?;
        if kind == "mutation" {
            if roots.contains(&"...") {
                return None;
            }
            fields.extend(roots.iter().map(|r| (*r).to_string()));
        }
    }
    Some(fields)
}

/// The index of the `{` that opens a definition's selection, past its name, variables and
/// directives.
fn skip_to_selection(tokens: &[&str], from: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, t) in tokens.iter().enumerate().skip(from) {
        depth += i64::from(*t == "(") - i64::from(*t == ")");
        if *t == "{" && depth == 0 {
            return Some(i);
        }
    }
    None
}

/// From the `{` at `from`: the index past its `}`, and the field names at its top level.
fn selection<'a>(tokens: &[&'a str], from: usize) -> (Option<usize>, Vec<&'a str>) {
    let mut roots = Vec::new();
    let (mut depth, mut parens) = (0i64, 0i64);
    for i in from..tokens.len() {
        let t = tokens[i];
        if parens != 0 || t == "(" || t == ")" {
            parens += i64::from(t == "(") - i64::from(t == ")");
        } else if t == "{" || t == "}" {
            depth += if t == "{" { 1 } else { -1 };
            if depth == 0 {
                return (Some(i + 1), roots);
            }
        } else if depth == 1 && (t == "..." || is_name(t)) {
            let before = i.checked_sub(1).map_or("", |j| tokens[j]);
            let after = tokens.get(i + 1).copied().unwrap_or("");
            if before != "@" && after != ":" {
                roots.push(t);
            }
        }
    }
    (None, roots)
}

/// Whether a token is a name.
fn is_name(t: &str) -> bool {
    t.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_and_comments_are_skipped() {
        assert_eq!(
            words(
                r#"query { a(x: "m { b }") # c { d }
                      e """ f "" g """ }"#
            ),
            ["query", "{", "a", "(", "x", ":", ")", "e", "}"]
        );
        assert_eq!(
            words(r#"{ a(s: "x\"y") }"#),
            ["{", "a", "(", "s", ":", ")", "}"]
        );
        // An unended string is one quote, and the rest is read.
        assert_eq!(words("\"x\n y"), ["\"", "x", "y"]);
        assert_eq!(words("\"\"\"x"), ["\"", "x"]);
    }

    #[test]
    fn a_comment_ends_at_a_carriage_return_too() {
        // GitHub reads `\r` as a line's end: a mutation after one is read, not hidden.
        let query = "query A { viewer { login } } # x\rmutation B { mergePullRequest(input: $i) { clientMutationId } }";
        assert_eq!(mutations(query).unwrap(), ["mergePullRequest"]);
    }

    #[test]
    fn root_fields_of_mutations() {
        assert_eq!(
            mutations("{ viewer { login } }").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            mutations("mutation($i: X!) { ok: mergePullRequest(input: $i) { id } createIssue(input: {a: \"}\"}) @skip(if: false) { id } }").unwrap(),
            ["mergePullRequest", "createIssue"]
        );
        assert!(mutations("subscription { x }").is_none());
        assert!(mutations("mutation { ...M }").is_none());
        assert!(mutations("mutation { a { b }").is_none());
        assert!(mutations("type X { a: Int }").is_none());
        assert!(mutations("mutation { ) a { b } }").is_none());
        assert!(mutations("query {}, mutation { a }").is_none());
    }
}
