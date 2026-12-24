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
/// mutation but talk. Its URL has no query string: the gate reads the body only.
pub(crate) fn check(gate: &Gate, req: &mut Req) -> Verdict {
    if req.path.contains('?') {
        return refuse(
            "GitHub GraphQL with a query string in its URL: the gate reads the body only",
        );
    }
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
    if words(&query).is_some_and(|w| w.iter().any(|w| SECRET_FIELDS.contains(w))) {
        return refuse("a repository's settings stay your person's");
    }
    if fields.iter().any(|f| f == "createRepository") {
        return refuse(
            "a new repository goes by REST, in the organization of a project: gh api orgs/ORG/repos -f name=NAME",
        );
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

/// The document's words, numbers and punctuation, its strings and comments left out, read as
/// GraphQL's spec (October 2021) reads it, so its strings end where GitHub's do. None if it holds
/// anything else: a string or block string that doesn't end, an escape GraphQL hasn't, a control
/// character, or a character no token has.
pub(crate) fn words(query: &str) -> Option<Vec<&str>> {
    if query
        .chars()
        .any(|c| c < ' ' && !matches!(c, '\t' | '\n' | '\r'))
    {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = query[at..].chars().next() {
        // White space, line ends and the byte order mark are no tokens.
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{feff}') {
            at += c.len_utf8();
            continue;
        }
        let (len, skipped) = token(&query[at..])?;
        if !skipped {
            out.push(&query[at..at + len]);
        }
        at += len;
    }
    Some(out)
}

/// The length of the token `rest` starts with, and whether it's a string or a comment; None if
/// GraphQL has no such token.
fn token(rest: &str) -> Option<(usize, bool)> {
    if rest.starts_with("\"\"\"") {
        return Some((block_string(rest)?, true));
    }
    if rest.starts_with('"') {
        return Some((string(rest)?, true));
    }
    if rest.starts_with('#') {
        // A comment ends at a line's end: `\n` or `\r`, as GraphQL reads it.
        return Some((rest.find(['\n', '\r']).unwrap_or(rest.len()), true));
    }
    if rest.starts_with("...") {
        return Some((3, false));
    }
    let first = rest.chars().next()?;
    if first.is_ascii_alphabetic() || first == '_' {
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        return Some((len, false));
    }
    if first == '-' || first.is_ascii_digit() {
        return Some((number(rest)?, false));
    }
    // GraphQL's punctuators, and the comma (no token to GraphQL; a word to the gate, which reads
    // no document with one between its definitions).
    "!$&()=:@[]{|},".contains(first).then_some((1, false))
}

/// The length of the block string (`"""…"""`) `rest` starts with; None if it doesn't end. In a
/// block string only `\"""` is an escape: every other backslash is just a backslash. None too
/// where a quote follows that escape or the closing `"""`: servers' readers part from the spec
/// in a run of quotes, and no client writes one.
fn block_string(rest: &str) -> Option<usize> {
    let mut at = 3;
    loop {
        let tail = rest.get(at..)?;
        if let Some(after) = tail.strip_prefix("\\\"\"\"") {
            if after.starts_with('"') {
                return None;
            }
            at += 4;
        } else if let Some(after) = tail.strip_prefix("\"\"\"") {
            return (!after.starts_with('"')).then_some(at + 3);
        } else {
            at += tail.chars().next()?.len_utf8();
        }
    }
}

/// The length of the string (`"…"`, on one line) `rest` starts with; None if it doesn't end on
/// its line (`\n` or `\r`), or holds an escape GraphQL hasn't.
fn string(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some(i + 1),
            '\n' | '\r' => return None,
            '\\' => escape(&mut chars)?,
            _ => {}
        }
    }
    None
}

/// Reads the escape after a string's `\`: one of `" \ / b f n r t`, or `u` and four hex digits.
fn escape(chars: &mut impl Iterator<Item = (usize, char)>) -> Option<()> {
    match chars.next()?.1 {
        '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => Some(()),
        'u' => (0..4)
            .all(|_| chars.next().is_some_and(|(_, c)| c.is_ascii_hexdigit()))
            .then_some(()),
        _ => None,
    }
}

/// The length of the number (`-1`, `0.5`, `2e10`) `rest` starts with; None if it isn't one as
/// GraphQL writes them, or a digit, `.` or a name's letter follows it.
fn number(rest: &str) -> Option<usize> {
    let b = rest.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut at = usize::from(b.first() == Some(&b'-'));
    let whole = digits(at);
    if whole == 0 || (whole > 1 && b[at] == b'0') {
        return None;
    }
    at += whole;
    if b.get(at) == Some(&b'.') {
        let part = digits(at + 1);
        if part == 0 {
            return None;
        }
        at += 1 + part;
    }
    if matches!(b.get(at), Some(b'e' | b'E')) {
        at += 1 + usize::from(matches!(b.get(at + 1), Some(b'+' | b'-')));
        let power = digits(at);
        if power == 0 {
            return None;
        }
        at += power;
    }
    let next = b.get(at).copied().unwrap_or(b' ');
    (!(next.is_ascii_alphanumeric() || next == b'_' || next == b'.')).then_some(at)
}

/// The root fields of every mutation in a document; None for a subscription, a fragment at a
/// mutation's root, or a document it can't read.
pub(crate) fn mutations(query: &str) -> Option<Vec<String>> {
    let tokens = words(query)?;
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
                "{", "a", "(", "x", ":", "-1.5e+3", ",", "y", ":", "0", ",", "z", ":", "10E2", ")",
                "}"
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
