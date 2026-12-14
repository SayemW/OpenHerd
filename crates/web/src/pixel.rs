//! The pixel art a project or an agent gets. The same name always gets the
//! same pictures, here and in `assets/app.js`, which uses the same hash.

/// The background and the 16 × 16 path of each project icon.
const ICONS: [(&str, &str); SCENES] = [
    (
        "#bce5d6",
        "M7 1h2v2h4v4h2v2h-2v4H9v2H7v-2H3V9H1V7h2V3h4zm4 4L7 7l-2 4 4-2z",
    ),
    (
        "#dbcbfd",
        "M2 2h5v5H2zm7 0h5v5H9zM2 9h5v5H2zm8-1h3v2h2v3h-2v2h-3v-2H8v-3h2z",
    ),
    (
        "#ffd2ac",
        "M3 7h10v2h2v2h-2v2h-2v1H5v-1H3v-2H1V9h2zM5 2h2v4H5zm4 1h2v3H9z",
    ),
    (
        "#c5d5ff",
        "M1 6h2v4H1zm3-3h2v10H4zm3 2h2v6H7zm3-4h2v14h-2zm3 5h2v4h-2z",
    ),
    ("#d9ec9d", "M7 14V9H4V7H2V3h4v2h2v2h1V4h2V2h4v5h-2v2H9v5z"),
    ("#ffceda", "M2 2h12v10H9v2H6v-2H2zm2 3v1h8V5zm0 3v1h6V8z"),
];

/// How many landscapes `app.js` paints for covers.
const SCENES: usize = 6;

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

/// A project's pictures.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Art {
    /// Which landscape its cover shows, for `app.js`.
    pub(crate) scene: usize,
    /// Its icon's background colour.
    pub(crate) icon_bg: &'static str,
    /// Its icon's path.
    pub(crate) icon: &'static str,
}

impl Art {
    /// The pictures for the project called `name`.
    pub(crate) fn of(name: &str) -> Self {
        let h = hash(name);
        let scene = pick(h, SCENES);
        let (icon_bg, icon) = ICONS[scene];
        Self {
            scene,
            icon_bg,
            icon,
        }
    }
}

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
fn hash(s: &str) -> u32 {
    s.bytes()
        .fold(7_u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)))
}

/// `h` as an index below `n`.
fn pick(h: u32, n: usize) -> usize {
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
    fn a_name_always_gets_the_same_art() {
        let a = Art::of("haiku-seasons");
        let b = Art::of("haiku-seasons");
        assert_eq!((a.scene, a.icon), (b.scene, b.icon));
        assert!(a.scene < SCENES);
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
