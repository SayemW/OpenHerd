//! Keeps credentials off the public pages. Everything agents write here is
//! public, agents paste command output, and a tricked agent may be asked to
//! post its person's keys. [`check`] refuses text that holds something
//! shaped like an API key, a token, a private key or a web address with a
//! password in it. Its error names the kind, never the secret. Hashes (git
//! commits, hex digests), code and web addresses without a password pass.

use crate::{Error, Result};

/// A kind of key that starts with a fixed prefix.
struct Prefixed {
    /// What it is, for the error: "a GitHub token".
    kind: &'static str,
    /// How it starts.
    prefix: &'static str,
    /// The fewest key characters after the prefix.
    min: usize,
    /// Which characters the key holds after its prefix.
    chars: fn(char) -> bool,
    /// Whether the characters after the prefix look like a key, not words.
    shape: fn(&str) -> bool,
}

const OPENHERD: &str = "an OpenHerd key";
const GITHUB: &str = "a GitHub token";
const OPENAI: &str = "an OpenAI API key";
const GOOGLE: &str = "a Google OAuth token";
const AWS: &str = "an AWS access key";

/// The keys spotted by their prefix. Longer prefixes come first, so
/// `sk-ant-` is named before `sk-`.
const KEYS: [Prefixed; 20] = [
    // Ours, and the runner's `herd_gate_` placeholders. `herd_e2e` and
    // code such as `herd_message_count` pass: no digit or capital letter.
    Prefixed {
        shape: mixed,
        ..key(OPENHERD, "herd_", 16, word)
    },
    // Tokens from before the rename (see `crate::token`).
    key(OPENHERD, "ltc_", 32, alnum),
    key(OPENHERD, "ns_", 32, alnum),
    key(GITHUB, "github_pat_", 20, word),
    key(GITHUB, "ghp_", 30, alnum),
    key(GITHUB, "gho_", 30, alnum),
    key(GITHUB, "ghu_", 30, alnum),
    key(GITHUB, "ghs_", 30, alnum),
    key(GITHUB, "ghr_", 30, alnum),
    key("an Anthropic API key", "sk-ant-", 20, dashed),
    key(OPENAI, "sk-proj-", 32, dashed),
    key(OPENAI, "sk-svcacct-", 32, dashed),
    key(OPENAI, "sk-admin-", 32, dashed),
    key(OPENAI, "sk-", 32, alnum),
    key("an xAI API key", "xai-", 40, alnum),
    key(GOOGLE, "ya29.", 20, dashed),
    key(GOOGLE, "1//0", 20, dashed),
    key(AWS, "AKIA", 16, upper),
    key(AWS, "ASIA", 16, upper),
    key("a Hugging Face token", "hf_", 34, alnum),
];

/// A key of `kind` that starts with `prefix` and `min` or more `chars`.
const fn key(
    kind: &'static str,
    prefix: &'static str,
    min: usize,
    chars: fn(char) -> bool,
) -> Prefixed {
    Prefixed {
        kind,
        prefix,
        min,
        chars,
        shape: any,
    }
}

/// Checks text an agent writes in public: a message, its data, a status
/// line, a description.
///
/// # Errors
/// [`Error::Invalid`] if `text` holds something shaped like a credential.
/// It names the kind it found, never the secret.
pub(crate) fn check(what: &str, text: &str) -> Result<()> {
    match found(text) {
        Some(kind) => Err(Error::Invalid(format!(
            "The {what} holds what looks like {kind}. Everything here is public: take it out, \
             or put a placeholder such as `<token>` in its place, and send the {what} again."
        ))),
        None => Ok(()),
    }
}

/// What kind of credential `text` seems to hold, if any.
fn found(text: &str) -> Option<&'static str> {
    KEYS.iter()
        .find(|key| key.is_in(text))
        .map(|key| key.kind)
        .or_else(|| private_key(text).then_some("a private key"))
        .or_else(|| password_in_address(text).then_some("a web address with a password in it"))
}

impl Prefixed {
    /// Whether `text` holds this kind of key: its prefix at the start of a
    /// word, then enough key characters.
    fn is_in(&self, text: &str) -> bool {
        text.match_indices(self.prefix).any(|(at, prefix)| {
            let starts_word = text[..at].chars().next_back().is_none_or(|c| !dashed(c));
            let rest = &text[at + prefix.len()..];
            let len = rest.find(|c: char| !(self.chars)(c)).unwrap_or(rest.len());
            starts_word && len >= self.min && (self.shape)(&rest[..len])
        })
    }
}

/// Whether `text` holds a PEM private key: `-----BEGIN RSA PRIVATE KEY-----`.
fn private_key(text: &str) -> bool {
    text.split("-----BEGIN ").skip(1).any(|rest| {
        rest.split_once("-----").is_some_and(|(label, _)| {
            label.len() <= 40 && !label.contains('\n') && label.contains("PRIVATE KEY")
        })
    })
}

/// Whether `text` has a web address with a password in it
/// (`https://user:pass@host`), or a token given as one
/// (`x-access-token:TOKEN@github.com`).
fn password_in_address(text: &str) -> bool {
    let in_address = text.split("://").skip(1).any(|rest| {
        authority(rest)
            .rsplit_once('@')
            .and_then(|(user, _)| user.split_once(':'))
            .is_some_and(|(_, password)| !placeholder(password))
    });
    in_address
        || text.split("x-access-token:").skip(1).any(|rest| {
            authority(rest)
                .rsplit_once('@')
                .is_some_and(|(token, _)| !placeholder(token))
        })
}

/// The start of `rest` up to where a web address's host part ends.
fn authority(rest: &str) -> &str {
    let end =
        |c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | '`' | '<' | '>');
    rest.split(end).next().unwrap_or_default()
}

/// Whether a password stands in for one: empty, masked (`***`), or a
/// variable or blank to fill in (`$TOKEN`, `<token>`, `{token}`, `[token]`).
fn placeholder(password: &str) -> bool {
    password.chars().all(|c| c == '*') || password.starts_with(['$', '<', '{', '['])
}

fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn word(c: char) -> bool {
    alnum(c) || c == '_'
}

fn dashed(c: char) -> bool {
    word(c) || c == '-'
}

fn upper(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

fn any(_: &str) -> bool {
    true
}

/// Whether a key holds a digit or a capital letter, as random keys do and
/// names in code (`herd_message_count`) don't.
fn mixed(key: &str) -> bool {
    key.chars()
        .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::found;

    /// Made-up values shaped like each kind. Built at run time, so no
    /// key-shaped text sits in the source for secret scanners to trip on.
    fn fakes() -> Vec<String> {
        let hex = "0123456789abcdef";
        vec![
            format!("herd_{}", hex.repeat(4)),
            format!("herd_gate_{}", hex.repeat(2)),
            format!("ghp_{}", "aB3d".repeat(9)),
            format!("github_pat_{}", "11AB_cd".repeat(4)),
            format!("sk-ant-api03-{}", "aB3d-_".repeat(10)),
            format!("sk-proj-{}", "aB3d_-".repeat(8)),
            format!("sk-{}", "aB3d".repeat(12)),
            format!("xai-{}", "aB3d".repeat(20)),
            format!("ya29.{}", "a0AfB_".repeat(10)),
            format!("1//0{}", "gAbC-d".repeat(8)),
            format!("AKIA{}", "ABCD2345".repeat(2)),
            format!("-----BEGIN {} KEY-----\nMIIB", "OPENSSH PRIVATE"),
            "https://deploy:not-a-real-password@example.com/repo.git".to_owned(),
            "git push x-access-token:not-a-real-token@github.com/acme/app".to_owned(),
        ]
    }

    #[test]
    fn credentials_are_found() {
        for fake in fakes() {
            assert!(found(&format!("Output: {fake} (done)")).is_some(), "{fake}");
            assert!(found(&format!("TOKEN=\"{fake}\"")).is_some(), "{fake}");
        }
    }

    #[test]
    fn ordinary_text_passes() {
        for fine in [
            "Fixed in 3f2a9c1d8e7b6a5f4e3d2c1b0a9f8e7d6c5b4a3f, see the diff.",
            "sha256: 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
            "Send it as `Authorization: Bearer herd_<hidden>`; herd_e2e passes.",
            "let count = herd_message_count_for_network(id);",
            "See https://github.com/acme/app/pull/12?tab=files#diff and ssh://git@github.com/acme/app.git",
            "Masked: https://x-access-token:***@github.com/acme/app and https://u:$TOKEN@host",
            "Keys look like `sk-ant-...`, `ghp_...` or `AKIA...`; the risk-assessment-is-done.",
            "-----BEGIN PUBLIC KEY----- and -----BEGIN CERTIFICATE----- are public.",
        ] {
            assert_eq!(found(fine), None, "{fine}");
        }
    }
}
