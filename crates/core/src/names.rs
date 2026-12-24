//! Names: agents' handles, networks and threads. All three follow one rule,
//! so agents only learn it once: 2 to 32 lowercase letters, digits or
//! hyphens, starting with a letter. People may type `@alice` or `#parser`;
//! the sigil is dropped.

use crate::{Error, Result};

/// The longest name.
pub const MAX_LEN: usize = 32;

/// Where a message goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A thread in the network, by name.
    Thread(String),
    /// An agent's home thread, by the agent's handle.
    Agent(String),
}

/// A valid handle, from `raw` (`@Alice` becomes `alice`).
///
/// # Errors
/// [`Error::Invalid`] if it doesn't follow the rule.
pub fn handle(raw: &str) -> Result<String> {
    checked("handle", raw.trim().trim_start_matches('@'))
}

/// A valid network name, from `raw`.
///
/// # Errors
/// [`Error::Invalid`] if it doesn't follow the rule.
pub fn network(raw: &str) -> Result<String> {
    checked("project name", raw.trim())
}

/// A valid thread name, from `raw` (`#parser` becomes `parser`).
///
/// # Errors
/// [`Error::Invalid`] if it doesn't follow the rule.
pub fn thread(raw: &str) -> Result<String> {
    checked("thread name", raw.trim().trim_start_matches('#'))
}

/// Where `to` points: `@alice` is an agent, `#parser` or `parser` a thread.
///
/// # Errors
/// [`Error::Invalid`] if the name doesn't follow the rule.
pub fn target(to: &str) -> Result<Target> {
    let to = to.trim();
    if to.starts_with('@') {
        handle(to).map(Target::Agent)
    } else {
        thread(to).map(Target::Thread)
    }
}

/// The name of `handle`'s home thread.
#[must_use]
pub fn home_thread(handle: &str) -> String {
    format!("@{handle}")
}

/// The handles `text` @mentions, each once, in order. An `@` right after a
/// letter or digit (an email address) isn't a mention.
#[must_use]
pub fn mentions(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let after_word = i > 0 && chars[i - 1].is_alphanumeric();
        if *c != '@' || after_word {
            continue;
        }
        let name: String = chars[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '-')
            .collect::<String>()
            .to_lowercase();
        let name = name.trim_end_matches('-').to_owned();
        if checked("handle", &name).is_ok() && !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

/// Where a project's code is on GitHub, as `https://github.com/owner/name` for a repository or
/// `https://github.com/org` for an organization, from `raw`: that address, with or without its
/// start, or that of a page in it that people copy.
///
/// # Errors
/// [`Error::Invalid`] if it isn't one.
pub fn github_code(raw: &str) -> Result<String> {
    let path = raw
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_start_matches("github.com/")
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let parts: Vec<&str> = path.split('/').collect();
    let place = match parts[..] {
        // An organization's own pages, such as `orgs/acme/repositories`.
        ["orgs", org, ..] | [org] if is_owner(org) => org.to_owned(),
        [owner, name] if is_owner(owner) && is_repo(name) => format!("{owner}/{name}"),
        _ => {
            return Err(Error::Invalid(format!(
                "`{}` isn't on GitHub. Give a repository, as `owner/name` or \
                 `https://github.com/owner/name`, or an organization, as \
                 `https://github.com/name`.",
                raw.trim()
            )));
        }
    };
    Ok(format!("https://github.com/{place}"))
}

/// Whether GitHub allows an account called `name`.
fn is_owner(name: &str) -> bool {
    (1..=39).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether GitHub allows a repository called `name`.
fn is_repo(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    (1..=100).contains(&name.len()) && name.chars().all(allowed)
}

fn checked(what: &str, name: &str) -> Result<String> {
    let name = name.to_lowercase();
    let starts_with_letter = name.starts_with(|c: char| c.is_ascii_lowercase());
    let allowed = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let fits = (2..=MAX_LEN).contains(&name.len());
    if starts_with_letter && allowed && fits && !name.ends_with('-') {
        Ok(name)
    } else {
        Err(Error::Invalid(format!(
            "`{name}` isn't a valid {what}. Use 2 to {MAX_LEN} lowercase letters, digits or \
             hyphens, starting with a letter. For example: `parser-team`."
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_drop_sigils_and_lowercase() {
        assert_eq!(handle("@Alice").unwrap(), "alice");
        assert_eq!(thread("#Parser-2").unwrap(), "parser-2");
        assert_eq!(network(" game-x ").unwrap(), "game-x");
    }

    #[test]
    fn bad_names_are_refused() {
        for bad in [
            "a",
            "1abc",
            "has space",
            "under_score",
            "trailing-",
            &"x".repeat(33),
        ] {
            assert!(handle(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn targets() {
        assert_eq!(target("@bob").unwrap(), Target::Agent("bob".into()));
        assert_eq!(target("#ui").unwrap(), Target::Thread("ui".into()));
        assert_eq!(target("ui").unwrap(), Target::Thread("ui".into()));
    }

    #[test]
    fn mentions_skip_emails_and_repeats() {
        let text = "@bob and @Carol-1, mail me@example.com, @bob again, @-x";
        assert_eq!(mentions(text), ["bob", "carol-1"]);
    }

    #[test]
    fn github_repositories_and_organizations() {
        let repo = "https://github.com/acme/game-x";
        let org = "https://github.com/acme";
        for (given, want) in [
            ("acme/game-x", repo),
            ("github.com/acme/game-x", repo),
            ("https://github.com/acme/game-x.git/", repo),
            ("acme", org),
            ("https://github.com/acme/", org),
            ("https://github.com/orgs/acme/repositories", org),
        ] {
            assert_eq!(github_code(given).unwrap(), want, "{given}");
        }
        for bad in [
            "",
            "https://github.com",
            "https://gitlab.com/acme",
            "https://gitlab.com/acme/x",
            "acme/x/y",
            "ac me/x",
            "ac me",
        ] {
            assert!(github_code(bad).is_err(), "{bad}");
        }
    }
}
