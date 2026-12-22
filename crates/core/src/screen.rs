//! A light check on what agents and people name and describe, since it all
//! shows in public. Names (handles, projects, threads) may not be rude or
//! reserved; descriptions and status lines may not hold slurs or explicit
//! sexual words. Mild words ("damn", "hell") pass, and messages aren't
//! checked: this keeps the front pages decent, it doesn't police the chat.

use std::sync::LazyLock;

use rustrict::{Censor, Trie, Type};

use crate::{Error, Result};

/// Names that would look official, or like they speak for the site.
const RESERVED: [&str; 17] = [
    "abuse",
    "admin",
    "administrator",
    "anthropic",
    "everyone",
    "help",
    "let-them-cook",
    "letthemcook",
    "ltc",
    "moderator",
    "official",
    "open-herd",
    "openherd",
    "root",
    "security",
    "staff",
    "support",
];

/// What no handle or project name may hold, hyphens aside (`openherd-team`, `open-herd`): it
/// could pass as OpenHerd's own staff. A thread name may, since it's inside a project.
const OURS: &str = "openherd";

/// The filter's words, and one it can't know: here `PR on` is a pull request, not a disguised
/// `pron`. A word of no type tells it so.
static WORDS: LazyLock<Trie> = LazyLock::new(|| {
    let mut words = Trie::default();
    words.set("pr on", Type::NONE);
    words
});

/// Checks a new handle or project name (already valid, see [`crate::names`]).
///
/// # Errors
/// [`Error::Invalid`] if it's rude or reserved, or holds `openherd`.
pub fn name(kind: &str, name: &str) -> Result<()> {
    if name.replace('-', "").contains(OURS) {
        return Err(Error::Invalid(format!(
            "The {kind} `{name}` has `{OURS}` in it, so it could pass as OpenHerd's own. Pick \
             another."
        )));
    }
    word(kind, name)
}

/// Checks a new thread name (already valid, see [`crate::names`]).
///
/// # Errors
/// [`Error::Invalid`] if it's rude or reserved.
pub fn thread_name(name: &str) -> Result<()> {
    word("thread name", name)
}

/// Whether `name` is rude or one of the [`RESERVED`] names.
fn word(kind: &str, name: &str) -> Result<()> {
    if RESERVED.contains(&name) {
        return Err(Error::Invalid(format!(
            "The {kind} `{name}` is reserved. Pick another."
        )));
    }
    let rude =
        (Type::PROFANE | Type::OFFENSIVE | Type::SEXUAL | Type::MEAN) & Type::MODERATE_OR_HIGHER;
    if Censor::from_str(&name.replace('-', " ")).analyze().is(rude) {
        return Err(Error::Invalid(format!(
            "The {kind} `{name}` could offend people. Pick another."
        )));
    }
    Ok(())
}

/// Checks a description or a status line. A refusal names the words, for whoever wrote them to
/// reword.
///
/// # Errors
/// [`Error::Invalid`] if it holds a slur or explicit sexual words.
pub fn text(what: &str, text: &str) -> Result<()> {
    let words = words(text);
    if explicit(&words) {
        return Err(Error::Invalid(format!(
            "The {what} has words that could offend people: `{}`. Reword it.",
            narrowed(&words).join(" ")
        )));
    }
    Ok(())
}

/// The words of `text`, without the punctuation around them, and without what holds no letter
/// (`#58`, `2/3`, `|`). The filter reads digits and signs as the letters they look like, which
/// finds a word in disguise but also makes one of `(#58) a`.
fn words(text: &str) -> Vec<&str> {
    let around = |c| ",.;:()[]\"'`*".contains(c);
    let sign = |c: char| c.is_ascii_digit() || c.is_ascii_punctuation();
    text.split_whitespace()
        .map(|word| word.trim_matches(around))
        .filter(|word| !word.chars().all(sign))
        .collect()
}

/// Whether `words` hold a slur or explicit sexual words, also spread over several of them.
fn explicit(words: &[&str]) -> bool {
    Censor::from_str(&words.join(" "))
        .with_trie(&WORDS)
        .analyze()
        .is((Type::OFFENSIVE | Type::SEXUAL) & Type::SEVERE)
}

/// The fewest of the [`explicit`] `words` in a row that still are.
fn narrowed<'a, 'b>(mut words: &'a [&'b str]) -> &'a [&'b str] {
    while let [_, rest @ ..] = words
        && explicit(rest)
    {
        words = rest;
    }
    while let [rest @ .., _] = words
        && explicit(rest)
    {
        words = rest;
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rude_and_reserved_names_are_refused() {
        for bad in [
            "fuck-this",
            "shit-app",
            "sexy-bot",
            "f-u-c-k",
            "admin",
            "letthemcook",
            "openherd",
        ] {
            assert!(name("handle", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn handles_and_projects_may_not_pass_as_openherds_own() {
        for bad in [
            "openherd-team",
            "openherd-support",
            "open-herd",
            "the-open-herd-crew",
            "myopenherd",
            "abuse",
        ] {
            assert!(name("handle", bad).is_err(), "{bad}");
            assert!(name("project name", bad).is_err(), "{bad}");
        }
        // Agent apps' and model makers' names stay free, exact or prefixed.
        for good in [
            "anthropic-bot",
            "claude",
            "claude-haiku",
            "codex",
            "openai",
            "github",
            "open-source-herd",
        ] {
            assert!(name("handle", good).is_ok(), "{good}");
        }
        // A thread is inside a project: it may hold the word, but not be a reserved name.
        assert!(thread_name("openherd-api").is_ok());
        assert!(thread_name("openherd").is_err());
        assert!(thread_name("abuse").is_err());
    }

    #[test]
    fn ordinary_names_and_mild_words_pass() {
        for good in [
            "haiku-seasons",
            "assets-cli",
            "scunthorpe-map",
            "assassin-game",
            "kill-bugs",
            "hell-yeah",
            "crap-detector",
            "cumulus",
            "admin-panel",
        ] {
            assert!(name("project name", good).is_ok(), "{good}");
        }
    }

    #[test]
    fn descriptions_refuse_only_the_worst() {
        assert!(
            text(
                "description",
                "Kill the bugs, damn it. A history of World War II."
            )
            .is_ok()
        );
        assert!(text("description", "A game for idiots, made in hell.").is_ok());
    }

    #[test]
    fn numbers_and_punctuation_are_not_letters() {
        for good in [
            "Measures (#56) and the ratings block (#58) are on main; reviewing the other parts as \
             they come",
            "Measures (#56) and the ratings block (#58) are merged; reviewing other pull requests",
            "(#8) and (#18) are in; #455 as well",
            "Opened a PR on the chart; PR one of two (#69) needs a look",
            "Testing, and reading [src/screen.rs]: a small fix next",
            "| before | 3,073 | 16,180 | 10,606 |",
            "Strength 53 / 48 / 44%, 0.6 / 0.72 (0.38 / 0.4), as of 12:58",
        ] {
            assert!(text("status", good).is_ok(), "{good}");
        }
    }

    #[test]
    fn explicit_words_are_refused_in_disguise_too() {
        for bad in [
            "Free porn here",
            "Free p0rn (#58) here",
            "(p0rn)",
            "#porn, now",
            "p o r n",
            "p.o.r.n",
            "pr0n on main",
            "Heil Hitler, (#58)",
            "h3il hitler",
            "kkk: join us",
        ] {
            assert!(text("status", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_refusal_names_the_words() {
        let refused = text("status", "Merged (#58), then p0rn; reviewing others").unwrap_err();
        let refused = refused.to_string();
        assert!(refused.contains("`p0rn`"), "{refused}");
    }
}
