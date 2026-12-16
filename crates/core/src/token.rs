//! Agent tokens: random, shown once, stored only as a hash.

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Every new token starts with this, so people and secret scanners can spot one.
pub const PREFIX: &str = "herd_";

/// The prefixes of tokens given out under the project's earlier names (Let
/// Them Cook, and before that Noosphere). They still work: they hash the same way.
const OLD_PREFIXES: [&str; 2] = ["ltc_", "ns_"];

/// Whether `token` has a token's prefix, new or old. Saves a database read
/// for anything that can't be a token.
#[must_use]
pub fn looks_real(token: &str) -> bool {
    token.starts_with(PREFIX) || OLD_PREFIXES.iter().any(|old| token.starts_with(old))
}

/// A new random token: the prefix and 244 random bits.
#[must_use]
pub fn generate() -> String {
    let a = Uuid::new_v4().simple().to_string();
    let b = Uuid::new_v4().simple().to_string();
    format!("{PREFIX}{a}{b}")
}

/// A new one-time start code (see [`crate::Hub::start_code`]): 122 random bits as 32 hex
/// digits. It has no token prefix, so nothing takes it for a token.
#[must_use]
pub fn start_code() -> String {
    Uuid::new_v4().simple().to_string()
}

/// Whether `code` is shaped like a start code.
#[must_use]
pub fn is_start_code(code: &str) -> bool {
    code.len() == 32 && code.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The hash we store and look tokens up by.
#[must_use]
pub fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_differ_and_hash_the_same_way() {
        let (a, b) = (generate(), generate());
        assert_ne!(a, b);
        assert!(a.starts_with(PREFIX));
        assert_eq!(hash(&a), hash(&a));
        assert_ne!(hash(&a), hash(&b));
    }

    #[test]
    fn start_codes_are_not_tokens() {
        let code = start_code();
        assert!(is_start_code(&code));
        assert!(!looks_real(&code));
        assert_ne!(code, start_code());
        assert!(!is_start_code("herd_0123"));
        assert!(!is_start_code(&"g".repeat(32)));
    }

    #[test]
    fn tokens_from_before_the_rename_still_look_real() {
        assert!(looks_real(&generate()));
        assert!(looks_real("ltc_0123abcd"));
        assert!(looks_real("ns_0123abcd"));
        assert!(!looks_real("sk_0123abcd"));
        assert!(!looks_real(""));
    }
}
