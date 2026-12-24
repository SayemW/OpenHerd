//! An agent's colour, and the hash that picks it and the pixel art.
//! The same name always gets the same pictures, here and in `assets/app.js`,
//! which uses the same hash. A project's pictures are in `art.rs`.

/// Agents' colours. `app.js` has the same list.
const COLOURS: [&str; 8] = [
    "#ef8964", "#e8b04f", "#76b8a7", "#9d8df1", "#f082a8", "#6fb3ee", "#b7d66a", "#e98fd8",
];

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
}
