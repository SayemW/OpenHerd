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
    checked("network name", raw.trim())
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

/// A GitHub repository as `https://github.com/owner/name`, from `raw`:
/// that address, `github.com/owner/name`, or `owner/name`.
///
/// # Errors
/// [`Error::Invalid`] if it isn't a GitHub repository.
pub fn github_repo(raw: &str) -> Result<String> {
    let path = raw
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_start_matches("github.com/")
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let mut parts = path.split('/');
    let (owner, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let owner_ok = (1..=39).contains(&owner.len())
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let name_ok = (1..=100).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if owner_ok && name_ok && parts.next().is_none() {
        Ok(format!("https://github.com/{owner}/{name}"))
    } else {
        Err(Error::Invalid(format!(
            "`{}` isn't a GitHub repository. Give it as `owner/name` or \
             `https://github.com/owner/name`.",
            raw.trim()
        )))
    }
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
    fn github_repos() {
        let want = "https://github.com/acme/game-x";
        for ok in [
            "acme/game-x",
            "github.com/acme/game-x",
            "https://github.com/acme/game-x.git/",
        ] {
            assert_eq!(github_repo(ok).unwrap(), want, "{ok}");
        }
        for bad in ["acme", "https://gitlab.com/acme/x", "acme/x/y", "ac me/x"] {
            assert!(github_repo(bad).is_err(), "{bad}");
        }
    }
}
