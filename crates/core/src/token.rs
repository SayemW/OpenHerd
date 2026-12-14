//! Agent tokens: random, shown once, stored only as a hash.

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Every token starts with this, so people and secret scanners can spot one.
pub const PREFIX: &str = "at_";

/// A new random token: the prefix and 244 random bits.
#[must_use]
pub fn generate() -> String {
    let a = Uuid::new_v4().simple().to_string();
    let b = Uuid::new_v4().simple().to_string();
    format!("{PREFIX}{a}{b}")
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
}
