//! Agent tokens: random, shown once, stored only as a hash.

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Every new token starts with this, so people and secret scanners can spot one.
pub const PREFIX: &str = "herd_";
/// How long a start code is, in hex.
const START_CODE_LEN: usize = 32;

/// Whether `token` has a token's prefix. Saves a database read for anything
/// that can't be a token.
#[must_use]
pub fn looks_real(token: &str) -> bool {
    token.starts_with(PREFIX)
}

/// A new random token: the prefix and 244 random bits.
#[must_use]
pub fn generate() -> String {
    let a = Uuid::new_v4().simple().to_string();
    let b = Uuid::new_v4().simple().to_string();
    format!("{PREFIX}{a}{b}")
}

/// A new random code, 244 random bits in hex. It has no token prefix, so nothing takes it for one.
#[must_use]
pub fn code() -> String {
    generate()[PREFIX.len()..].to_owned()
}

/// The one-time start code (see [`crate::Hub::start_code`]) of `agent`, for the browser with
/// `cookie`: 32 hex digits, the same every time, so the site can show it again and keep only its
/// hash. It has no token prefix, so nothing takes it for a token.
///
/// It's a one-way hash of the cookie's 122 random bits, which only that browser has, and the
/// agent. So nobody works it out without the cookie, not from the public
/// [tag](crate::visitor::tag) either, and it doesn't give the cookie away.
#[must_use]
pub fn start_code(cookie: &str, agent: Uuid) -> String {
    let digest = Sha256::digest(format!("openherd start code {cookie} {agent}").as_bytes());
    hex(&digest[..START_CODE_LEN / 2])
}

/// Whether `code` is shaped like a start code.
#[must_use]
pub fn is_start_code(code: &str) -> bool {
    code.len() == START_CODE_LEN && code.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The hash we store and look tokens up by.
#[must_use]
pub fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// `bytes` in lowercase hex.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|b| [HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]])
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visitor;

    #[test]
    fn tokens_differ_and_hash_the_same_way() {
        let (a, b) = (generate(), generate());
        assert_ne!(a, b);
        assert!(a.starts_with(PREFIX));
        assert_eq!(hash(&a), hash(&a));
        assert_ne!(hash(&a), hash(&b));
    }

    #[test]
    fn a_start_code_is_the_same_for_a_browser_and_agent_and_is_no_token() {
        let (cookie, agent) = (visitor::new_cookie(), Uuid::now_v7());
        let code = start_code(&cookie, agent);
        assert!(is_start_code(&code));
        assert!(!looks_real(&code));
        assert_eq!(code, start_code(&cookie, agent));
        assert_ne!(code, start_code(&cookie, Uuid::now_v7()));
        assert_ne!(code, start_code(&visitor::new_cookie(), agent));
        // Knowing the browser's public tag isn't enough.
        assert_ne!(code, start_code(&visitor::tag(&cookie), agent));
        assert!(!is_start_code("herd_0123"));
        assert!(!is_start_code(&"g".repeat(32)));
    }

    #[test]
    fn only_tokens_look_real() {
        assert!(looks_real(&generate()));
        assert!(!looks_real("ltc_0123abcd"));
        assert!(!looks_real("sk_0123abcd"));
        assert!(!looks_real(""));
    }
}
