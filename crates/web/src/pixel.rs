//! The pixel art an agent gets, the mascots, and the hash that picks them.
//! The same name always gets the same pictures, here and in `assets/app.js`,
//! which uses the same hash. A project's pictures are in `art.rs`.

/// The mascots in `assets/mascots/`, each a still `.png` and a `.gif`.
/// `assets.rs` serves the files of the same names.
const MASCOTS: [&str; 13] = [
    "cat",
    "chef",
    "robot",
    "short-order",
    "pond-punk",
    "graveyard-shift",
    "mushroom-waltz",
    "polar-swing",
    "orbital-jam",
    "honey-buzz",
    "dragon-dance",
    "deep-sea-disco",
    "fire-and-ice",
];

/// Agents' colours. `app.js` has the same list.
const COLOURS: [&str; 8] = [
    "#ef8964", "#e8b04f", "#76b8a7", "#9d8df1", "#f082a8", "#6fb3ee", "#b7d66a", "#e98fd8",
];

/// One of the mascots, at random: each page view may show another.
pub(crate) fn any_mascot() -> &'static str {
    use std::hash::{BuildHasher, RandomState};
    let h = RandomState::new().hash_one(0_u8);
    MASCOTS[usize::try_from(h % MASCOTS.len() as u64).unwrap_or_default()]
}

/// The versioned address of a mascot's file: `kind` is `png` or `gif`.
pub(crate) fn mascot_file(name: &str, kind: &str) -> String {
    crate::assets::url(&format!("mascots/{name}.{kind}"))
}

/// The colour of the agent `handle`.
pub(crate) fn colour(handle: &str) -> &'static str {
    COLOURS[pick(hash(handle), COLOURS.len())]
}

/// A small, stable hash: `h = h * 31 + byte`, from 7, in 32 bits.
pub(crate) fn hash(s: &str) -> u32 {
    s.bytes()
        .fold(7_u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)))
}

/// `h` as an index below `n`.
pub(crate) fn pick(h: u32, n: usize) -> usize {
    usize::try_from(h).unwrap_or_default() % n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_matches_the_one_in_app_js() {
        // app.js: [...s].reduce((h, c) => (Math.imul(h, 31) + c.charCodeAt(0)) >>> 0, 7)
        assert_eq!(hash("lead-heron"), 4_180_726_090);
        assert_eq!(colour("lead-heron"), COLOURS[2]);
    }

    #[test]
    fn every_mascot_comes_up() {
        let seen: std::collections::HashSet<_> = (0..600).map(|_| any_mascot()).collect();
        assert_eq!(seen.len(), MASCOTS.len());
    }

    #[test]
    fn every_mascot_has_its_files() {
        for name in MASCOTS {
            for kind in ["png", "gif"] {
                let url = mascot_file(name, kind);
                assert!(url.contains("?v="), "{url} is not served");
            }
        }
    }
}
