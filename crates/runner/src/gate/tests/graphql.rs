//! GitHub's GraphQL: queries, and the mutations that only talk (pull requests, issues, comments,
//! reviews, reactions); never a merge, a commit or a setting, however it's written.

use serde_json::json;

use super::call;
use super::github::fixture;
use crate::gate::rules::graphql::{mutations, words};

const GRAPHQL: &str = "https://api.github.com/graphql";

#[rustfmt::skip]
const ALLOWED: [(&str, &str); 9] = [
    ("a query (gh pr list, view, checks)", r#"query PullRequestList($owner: String!) { repository(owner: $owner, name: "x") { pullRequests(first: 30) { nodes { number title } } } }"#),
    ("an unnamed query", "{ viewer { login } }"),
    ("open a pull request (gh pr create)", "mutation PullRequestCreate($input: CreatePullRequestInput!) { createPullRequest(input: $input) { pullRequest { id url } } }"),
    ("open an issue, with its input written out", r#"mutation { createIssue(input: {repositoryId: "R_1", title: "a } b"}) { issue { url } } }"#),
    ("comment and react together", "mutation { addComment(input: $a) { clientMutationId } r: addReaction(input: $b) { reaction { content } } }"),
    ("a review (gh pr review)", "mutation PullRequestReviewAdd($input: AddPullRequestReviewInput!) { addPullRequestReview(input: $input) { clientMutationId } }"),
    ("a query that only mentions a merge in a string", r#"query { search(query: "mutation { mergePullRequest }", type: ISSUE, first: 1) { issueCount } }"#),
    ("a directive on a mutation's field", "mutation { createIssue(input: $i) @include(if: true) { issue { id } } }"),
    ("numbers, escapes, and a backslash in a block string", r#"query { search(query: """a \ b \""" c""", first: 10) { issueCount } a(x: -1.5e3, s: "\u00e9\n\"") { b } }"#),
];

#[rustfmt::skip]
const REFUSED: [(&str, &str); 23] = [
    ("merge a pull request (gh pr merge)", r#"mutation { mergePullRequest(input: {pullRequestId: "P"}) { clientMutationId } }"#),
    ("a merge under another name", "mutation { ok: mergePullRequest(input: $i) { clientMutationId } }"),
    ("a merge next to an issue", "mutation { createIssue(input: $a) { issue { id } } mergePullRequest(input: $b) { clientMutationId } }"),
    ("a merge in a second operation", "query A { viewer { login } } mutation B { mergePullRequest(input: $b) { clientMutationId } }"),
    ("a commit", "mutation { createCommitOnBranch(input: $i) { commit { oid } } }"),
    ("a merge in a fragment", "mutation { ...M } fragment M on Mutation { mergePullRequest(input: $i) { clientMutationId } }"),
    ("a merge in an inline fragment", "mutation { ... on Mutation { mergePullRequest(input: $i) { clientMutationId } } }"),
    ("a branch rule", "mutation { deleteBranchProtectionRule(input: $i) { clientMutationId } }"),
    ("a collaborator", "mutation { updateRepositoryCollaborator(input: $i) { clientMutationId } }"),
    ("a subscription", "subscription { x }"),
    ("a repository's security alerts", r#"query { repository(owner: "me", name: "mine") { vulnerabilityAlerts(first: 9) { nodes { id } } } }"#),
    ("a document it can't read", "mutation { createIssue(input: $i) { issue { id } }"),
    // GraphQL's comments end at \r as well as \n, but GitHub's only at \n: what stands between is a
    // word to one reader and not to the other.
    ("a merge after a comment ended by a carriage return", "query A { viewer { login } } # x\rmutation B { mergePullRequest(input: $b) { clientMutationId } }"),
    ("a merge hidden by a brace GitHub takes for a comment", "mutation { addComment(input: $a) { clientMutationId #\r y {\n } deleteRef(input: $b) { clientMutationId #\r }\n } }"),
    ("a merge in a block string's shadow", r#"query { search(query: """x""", type: ISSUE, first: 1) { issueCount } } mutation { mergePullRequest(input: $i) { clientMutationId } }"#),
    ("a merge with a unicode escape before it", r#"query { search(query: """, type: ISSUE, first: 1) { issueCount } } mutation { mergePullRequest(input: $i) { clientMutationId } }"#),
    // In a block string only \""" is an escape: `\\"""` is a backslash, then an escaped quote.
    // The gate read the backslash as escaping the next, ended the string there, and took the
    // merge for the inside of a second string.
    ("a merge hidden by a block string's backslash", r#"query { a(s: """\\""", b: """) { x } } mutation { mergePullRequest(input: $i) { clientMutationId } } # """) { x } }"#),
    ("a merge hidden by a block string's backslash, beside an issue", r#"mutation { createIssue(input: {title: """\\""", body: """}) { issue { id } } mergePullRequest(input: $i) { clientMutationId } } # """}) { issue { id } } }"#),
    ("a string that doesn't end", r#"{ a(x: "abc) { b } }"#),
    ("a block string that doesn't end", r#"{ a(x: """abc) { b } }"#),
    ("a string with an escape GraphQL hasn't", r#"{ a(x: "\q") { b } }"#),
    ("a string a carriage return ends", "{ a(x: \"a\rb\") { b } }"),
    ("a character GraphQL has no token for", "{ viewer { login ; } }"),
];

#[test]
fn graphql_queries_and_mutations_that_only_talk() {
    let fx = fixture();
    let post = |query: &str| {
        call("POST", GRAPHQL)
            .json(&json!({"query": query, "variables": {}}))
            .auth("token openherd-gate-adds-the-real-key")
    };
    for (what, query) in ALLOWED {
        let auth = fx.allows(what, &post(query)).header("authorization");
        assert_eq!(auth.as_deref(), Some("bearer gh-test-token"), "{what}");
    }
    for (what, query) in REFUSED {
        fx.refuses(what, &post(query), None);
    }
    let not_json = call("POST", GRAPHQL).body(b"mutation { mergePullRequest }");
    fx.refuses("a body that isn't JSON", &not_json, None);
    let twice = br#"{"query": "{ viewer { login } }", "query": "mutation { mergePullRequest(input: $i) { clientMutationId } }"}"#;
    fx.refuses(
        "two queries in one body",
        &call("POST", GRAPHQL).body(twice),
        None,
    );
    fx.refuses("a GET", &call("GET", GRAPHQL), None);
}

#[test]
fn graphql_with_a_query_string_in_its_url_is_refused() {
    let fx = fixture();
    let query = json!({"query": "{ viewer { login } }"});
    for url in [
        format!("{GRAPHQL}?query=mutation%7BmergePullRequest%7D"),
        format!("{GRAPHQL}?"),
    ] {
        let c = call("POST", &url)
            .json(&query)
            .auth("token openherd-gate-adds-the-real-key");
        fx.refuses(&url, &c, Some("query string"));
    }
}

#[test]
fn strings_and_comments_are_skipped() {
    assert_eq!(
        words(
            r#"query { a(x: "m { b }") # c { d }
                  e """ f "" g """ }"#
        )
        .unwrap(),
        ["query", "{", "a", "(", "x", ":", ")", "e", "}"]
    );
    assert_eq!(
        words(r#"{ a(s: "x\"y") }"#).unwrap(),
        ["{", "a", "(", "s", ":", ")", "}"]
    );
    // A string that doesn't end: the document can't be read.
    assert!(words("\"x\n y\"").is_none());
    assert!(words("\"x\r y\"").is_none());
    assert!(words("\"\"\"x").is_none());
}

#[test]
fn a_block_strings_only_escape_is_an_escaped_triple_quote() {
    // Spec, Block Strings: `\"""` is an escape; any other backslash is itself.
    assert_eq!(words(r#""""a \""" b""" c"#).unwrap(), ["c"]);
    assert_eq!(words(r#""""a \n \u \ """ c"#).unwrap(), ["c"]);
    // A backslash, then `\"""`: the string goes on past it.
    assert_eq!(words(r#""""a \\""" b""" c"#).unwrap(), ["c"]);
    assert!(words(r#""""a \\""" b"#).is_none());
    assert_eq!(words(r#""""a ""\""" """ b"#).unwrap(), ["b"]);
    assert_eq!(words(r#"["""a""" "" """b"""]"#).unwrap(), ["[", "]"]);
    // A quote right after the escape, or after the closing quotes: refused.
    assert!(words(r#""""a \"""" """ b"#).is_none());
    assert!(words(r#""""a"""" b"#).is_none());
    assert!(words(r#""""a""""""b""""#).is_none());
}

#[test]
fn a_strings_escapes_are_graphqls_only() {
    for good in [
        r#""\" \\ \/ \b \f \n \r \t""#,
        r#""\u00e9\uD83D\uDE00""#,
        "\"é 😀\"",
    ] {
        assert_eq!(words(good).unwrap(), Vec::<&str>::new(), "{good}");
    }
    for bad in [r#""\q""#, r#""\u00g0""#, r#""\u{e9}""#, r#""\x41""#, "\"\\"] {
        assert!(words(bad).is_none(), "{bad}");
    }
}

#[test]
fn numbers_names_and_stray_characters() {
    assert_eq!(
        words("{ a(x: -1.5e+3, y: 0, z: 10E2) }").unwrap(),
        [
            "{", "a", "(", "x", ":", "-1.5e+3", ",", "y", ":", "0", ",", "z", ":", "10E2", ")", "}"
        ]
    );
    assert_eq!(words("\u{feff}{ a }").unwrap(), ["{", "a", "}"]);
    for bad in [
        "01", "1.", "1x", "1.5.2", "-", "1e", ".5", "..", "a ; b", "a\u{0}b", "a\u{b}b",
        "a\u{a0}b", "é",
    ] {
        assert!(words(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_carriage_return_ends_a_line_only_with_its_newline() {
    assert_eq!(words("{ a # b\r\n c }\r\n").unwrap(), ["{", "a", "c", "}"]);
    for alone in [
        "{ a # b\r c\n }",
        "{ a }\r",
        "{\r a }",
        "{ a }\n\r",
        "{ a }\r\r\n",
    ] {
        assert!(words(alone).is_none(), "{alone:?}");
    }
}

/// Named as a form, the JSON the gate read may be a form with another query.
#[test]
fn a_graphql_body_goes_on_as_the_json_the_gate_read() {
    let query = json!({"query": "{ viewer { login } }", "x": "&query=mutation { x }"});
    let sent = fixture().allows("a query", &call("POST", GRAPHQL).json(&query));
    let kind = sent.header("content-type");
    assert_eq!(kind.as_deref(), Some("application/json"));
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
