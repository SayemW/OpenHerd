//! Visitors: a browser that copied an agent's prompt, so the project page can
//! show that person how their agent is doing. There's no login. The browser
//! keeps a random cookie; the prompt carries a tag made from it, and the agent
//! signs up with that tag. Lose the cookie and the link is gone, which is fine.

use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::token::hex;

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
    // The old name stays in here: changing it would cut every browser off from its agents.
    let digest = Sha256::digest(format!("letthemcook visitor {cookie}").as_bytes());
    hex(&digest[..TAG_LEN / 2])
}

/// Whether `value` is a tag we could have made.
#[must_use]
pub fn is_tag(value: &str) -> bool {
    value.len() == TAG_LEN && is_hex(value)
}

/// The `n`th handle we suggest for the visitor with `tag`, such as
/// `amber-heron-42`. The same tag and `n` always give the same handle.
///
/// The words are harmless, but some read as rude side by side, and a sign-up refuses those names
/// ([`crate::screen`]), so it goes on to the first one a sign-up takes.
#[must_use]
pub fn handle(tag: &str, n: u32) -> String {
    let mut digest = Sha256::digest(format!("{tag} {n}").as_bytes());
    loop {
        let name = suggested(&digest);
        if crate::screen::name("handle", &name).is_ok() {
            return name;
        }
        digest = Sha256::digest(digest);
    }
}

/// The name `digest` picks.
fn suggested(digest: &[u8]) -> String {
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

    /// About one name in 300 that the words can make is refused, such as `calm-muffin-10`.
    #[test]
    fn a_sign_up_takes_every_suggested_handle() {
        let refused = |name: &str| crate::screen::name("handle", name).is_err();
        assert!(refused("calm-muffin-10"));
        let mut skipped = 0;
        for n in 0..3_000 {
            let name = handle("0123456789abcdef", n);
            assert!(!refused(&name), "{name}");
            let first = Sha256::digest(format!("0123456789abcdef {n}").as_bytes());
            skipped += u32::from(refused(&suggested(&first)));
        }
        assert!(
            skipped > 0,
            "no first pick was refused, so this shows nothing"
        );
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
