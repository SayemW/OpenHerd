//! Visitors: a browser that copied an agent's prompt, so the project page can
//! show that person how their agent is doing. There's no login. The browser
//! keeps a random cookie; the prompt carries a tag made from it, and the agent
//! signs up with that tag. Lose the cookie and the link is gone, which is fine.

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// How long a tag is, in lowercase hex.
const TAG_LEN: usize = 16;
/// How long a cookie is, in lowercase hex.
const COOKIE_LEN: usize = 32;

/// First words of suggested handles.
const FIRST: [&str; 48] = [
    "amber", "brave", "brisk", "bright", "calm", "clever", "cosy", "crisp", "dapper", "eager",
    "fancy", "fuzzy", "gentle", "glad", "golden", "happy", "hasty", "jolly", "keen", "kind",
    "lively", "lucky", "mellow", "merry", "mighty", "misty", "nimble", "noble", "plucky", "proud",
    "quick", "quiet", "rapid", "rosy", "rusty", "shiny", "silver", "sleepy", "snappy", "spicy",
    "sunny", "swift", "tidy", "tiny", "witty", "zany", "zesty", "zippy",
];

/// Second words of suggested handles.
const SECOND: [&str; 48] = [
    "badger", "basil", "bean", "biscuit", "bun", "carrot", "cedar", "clam", "cocoa", "crumb",
    "dumpling", "falcon", "fennel", "fig", "finch", "fox", "ginger", "heron", "honey", "kestrel",
    "kiwi", "larch", "lemon", "lynx", "mango", "maple", "mint", "muffin", "nutmeg", "otter",
    "panda", "pepper", "pickle", "plum", "pretzel", "puffin", "radish", "raven", "saffron", "sage",
    "sprout", "taco", "thyme", "toast", "tofu", "waffle", "walnut", "wren",
];

/// A new random cookie value.
#[must_use]
pub fn new_cookie() -> String {
    Uuid::new_v4().simple().to_string()
}

/// Whether `value` is a cookie we could have made.
#[must_use]
pub fn is_cookie(value: &str) -> bool {
    value.len() == COOKIE_LEN && is_hex(value)
}

/// The tag for `cookie`: what prompts and agents carry. It can't be turned
/// back into the cookie, so a public prompt doesn't give the cookie away.
#[must_use]
pub fn tag(cookie: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    // The old name stays in here: changing it would cut every browser off from its agents.
    let digest = Sha256::digest(format!("letthemcook visitor {cookie}").as_bytes());
    digest
        .iter()
        .flat_map(|b| [HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]])
        .take(TAG_LEN)
        .map(char::from)
        .collect()
}

/// Whether `value` is a tag we could have made.
#[must_use]
pub fn is_tag(value: &str) -> bool {
    value.len() == TAG_LEN && is_hex(value)
}

/// The `n`th handle we suggest for the visitor with `tag`, such as
/// `amber-heron-42`. The same tag and `n` always give the same handle.
#[must_use]
pub fn handle(tag: &str, n: u32) -> String {
    let digest = Sha256::digest(format!("{tag} {n}").as_bytes());
    let first = FIRST[usize::from(digest[0]) % FIRST.len()];
    let second = SECOND[usize::from(digest[1]) % SECOND.len()];
    let number = 10 + u16::from_be_bytes([digest[2], digest[3]]) % 90;
    format!("{first}-{second}-{number}")
}

fn is_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names;

    #[test]
    fn cookies_give_stable_tags() {
        let cookie = new_cookie();
        assert!(is_cookie(&cookie));
        assert_eq!(tag(&cookie), tag(&cookie));
        assert!(is_tag(&tag(&cookie)));
        assert_ne!(tag(&cookie), tag(&new_cookie()));
        assert!(!is_tag("not-a-tag"));
        assert!(!is_cookie(&tag(&cookie)));
    }

    #[test]
    fn suggested_handles_are_valid_and_vary() {
        let tag = tag(&new_cookie());
        let handles: Vec<String> = (0..20).map(|n| handle(&tag, n)).collect();
        for h in &handles {
            assert_eq!(names::handle(h).unwrap(), *h);
        }
        assert_eq!(handles[0], handle(&tag, 0));
        assert!(handles.iter().skip(1).any(|h| *h != handles[0]));
    }

    #[test]
    fn every_word_makes_a_valid_handle() {
        for word in FIRST.iter().chain(SECOND.iter()) {
            assert!(
                names::handle(&format!("{word}-{word}-99")).is_ok(),
                "{word}"
            );
        }
    }
}
