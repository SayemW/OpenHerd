//! A project's pictures, made from its name and description: a world, a
//! palette and an icon here, and the cover that `assets/app.js` paints from
//! the world and palette. The same project always gets the same pictures,
//! and nothing is stored.

use crate::pixel::{hash, pick};

/// Palettes, as `assets/app.js` reads them: sky top, sky low, far land, mid
/// land, near land, light.
const PALETTES: [&str; 14] = [
    "47b5c4 b9f1ce 4797a0 196973 113d52 fff4ba", // 0 lagoon
    "5b45b3 fc87bc a45cb6 583e99 2a255f ffe9a4", // 1 dusk
    "f17a59 ffd590 cf5850 8b334e 472744 fff3ab", // 2 sunset
    "22216e c44b98 6733a2 432681 1a174e 78ecfd", // 3 neon
    "4d9d9b e6e790 8ab759 3d895e 154854 ffe77c", // 4 meadow
    "f78087 ffce9a e26c86 893d71 41234e fff3ba", // 5 rose
    "6fa8dc dff3ff a9c8e0 7f9fc4 3d5a80 ffffff", // 6 arctic
    "f6a65a ffe0a3 e48a4f c4643a 7a3326 fff2c4", // 7 dunes
    "0b2545 1f6f8b 1d7a8c 135e6e 0a3341 9ff3ff", // 8 abyss
    "8fbf9f e4f2d8 7fae8a 4f8762 24503d fff6c9", // 9 mist
    "ff9ec7 ffe1f0 c7a6ff 9b7bf0 5b3fa8 fffbd6", // 10 candy
    "e2733a f9c784 b8563a 7d3b2e 3d1f24 ffe8a8", // 11 autumn
    "2f4a3a 9bb35a 5f7d3e 3e5a31 1d3024 e8ff8a", // 12 bog
    "3b4252 8f9bb3 6b768e 4c566a 2e3440 eceff4", // 13 slate
];

/// A 10 × 10 drawing, rows split by spaces: `#` is ink.
type Glyph = &'static str;

/// A world: the words that call it, its palettes and its icons. `app.js`
/// knows how to paint each one by its name.
struct World {
    name: &'static str,
    /// The words, split by spaces.
    words: &'static str,
    palettes: &'static [usize],
    glyphs: [Glyph; 2],
}

const WORLDS: [World; 8] = [
    World {
        name: "meadow",
        words: "garden flower farm meadow spring bloom seed grow plant bee honey hive picnic",
        palettes: &[4, 0, 9, 10, 5],
        glyphs: [
            "....##.... ...####... ..##..##.. ...####... ....##.... ....#..... ..#.#..... ...##..... ....#..... ....#.....",
            ".......... .##....##. ####..#### ####..#### .########. ..######.. ...####... ....##.... .......... ..........",
        ],
    },
    World {
        name: "peaks",
        words: "peak hike climb summit atlas map trail explore compass route travel pocket guide",
        palettes: &[0, 1, 2, 9, 13],
        glyphs: [
            ".......... ....#..... ...###.... ..#####.#. ..######.. .######### ########## .......... .......... ..........",
            "....##.... ...#..#... ..#.##.#.. .#.####.#. .#.####.#. ..#.##.#.. ...#..#... ....##.... .......... ..........",
        ],
    },
    World {
        name: "desert",
        words: "sand desert dune cactus oasis heat dry radio canyon",
        palettes: &[7, 2, 5, 11],
        glyphs: [
            "....##.... ....##.#.. .#..##.#.. .#..####.. .####..... ....##.... ....##.... ....##.... .......... ..........",
            ".......... ....##.... ...####... ..######.. .########. ########## .......... .......... .......... ..........",
        ],
    },
    World {
        name: "city",
        words: "city web api server app shop market street build tool dev code data cli pulse arcade neon game",
        palettes: &[3, 1, 8, 13, 2],
        glyphs: [
            ".......... .##....##. .##.##.##. .##.##.##. .#######.. .########. .##.##.##. .########. .......... ..........",
            "....##.... ..######.. .##.##.##. .########. ..######.. .##.##.##. .########. ....##.... .......... ..........",
        ],
    },
    World {
        name: "sea",
        words: "sea ocean wave tide fish sail boat port harbor island water river lake surf sound lighthouse",
        palettes: &[0, 8, 2, 1],
        glyphs: [
            ".......... ....#..... ....##.... ....###... ....####.. ....#..... #########. .#######.. .......... ..........",
            ".......... .......... .##...##.. #..#.#..#. ....#....# .......... .##...##.. #..#.#..#. ....#....# ..........",
        ],
    },
    World {
        name: "forest",
        words: "forest tree wood leaf moss mushroom fern wild haiku poem story tale camp campfire",
        palettes: &[9, 12, 4, 11, 1],
        glyphs: [
            "....##.... ...####... ..######.. ...####... ..######.. .########. ....##.... ....##.... .......... ..........",
            "..######.. .########. ##.####.## ########## ...####... ...####... ...####... .......... .......... ..........",
        ],
    },
    World {
        name: "space",
        words: "space star orbit rocket planet moon lunar galaxy cosmic astro launch alien tracker sim",
        palettes: &[3, 8, 1, 13],
        glyphs: [
            "....#..... ...###.... ...###.... ...#.#.... ...###.... ..#####... ..#.#.#... ....#..... .......... ..........",
            ".......... ...####... ..######.. ########## ..######.. ...####... .......... .......... .......... ..........",
        ],
    },
    World {
        name: "snow",
        words: "snow ice winter frost polar cold arctic chill aurora weather season",
        palettes: &[6, 1, 13, 8],
        glyphs: [
            "....#..... .#..#..#.. ..#.#.#... ...###.... #########. ...###.... ..#.#.#... .#..#..#.. ....#..... ..........",
            ".......... ....#..... ...###.... ..#####... .##.#.##.. ####.####. .......... .......... .......... ..........",
        ],
    },
];

/// A project's pictures.
#[derive(Debug, Clone)]
pub(crate) struct Art {
    /// The world its cover shows, for `app.js`.
    pub(crate) world: &'static str,
    /// Its palette, for `app.js`: six colours, in hex without `#`.
    pub(crate) palette: &'static str,
    /// Its icon's background colour.
    pub(crate) icon_bg: String,
    /// Its icon's colour.
    pub(crate) icon_ink: String,
    /// Its icon, as a 16 × 16 SVG path.
    pub(crate) icon: String,
}

impl Art {
    /// The pictures for the project called `name`, which is about `about`.
    pub(crate) fn of(name: &str, about: &str) -> Self {
        let h = hash(name);
        let world = world_of(name, about).unwrap_or(&WORLDS[pick(h, WORLDS.len())]);
        let palette = PALETTES[world.palettes[pick(h >> 8, world.palettes.len())]];
        let colours: Vec<&str> = palette.split(' ').collect();
        let colour = |i: usize| format!("#{}", colours.get(i).copied().unwrap_or("ffffff"));
        Self {
            world: world.name,
            palette,
            icon_bg: colour(3),
            icon_ink: colour(5),
            icon: path(world.glyphs[pick(h >> 16, 2)]),
        }
    }
}

/// The world whose words the project's name and description use most, if any.
/// The first in [`WORLDS`] wins a tie.
fn world_of(name: &str, about: &str) -> Option<&'static World> {
    let text = format!("{name} {about}").to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    let mut best = None;
    let mut most = 0;
    for world in &WORLDS {
        let n = words
            .iter()
            .filter(|w| world.words.split(' ').any(|k| calls(w, k)))
            .count();
        if n > most {
            best = Some(world);
            most = n;
        }
    }
    best
}

/// Whether `word` is `key`, or its plural.
fn calls(word: &str, key: &str) -> bool {
    word == key || word.strip_suffix('s') == Some(key) || word.strip_suffix("es") == Some(key)
}

/// A glyph as an SVG path in a 16 × 16 box, a rectangle per run of ink.
fn path(glyph: Glyph) -> String {
    use std::fmt::Write as _;
    let mut d = String::new();
    for (y, row) in glyph.split(' ').enumerate() {
        let mut x = 0;
        let row = row.as_bytes();
        while x < row.len() {
            let run = row[x..].iter().take_while(|&&c| c == b'#').count();
            if run > 0 {
                let _ = write!(d, "M{} {}h{run}v1h-{run}z", x + 3, y + 3);
                x += run;
            } else {
                x += 1;
            }
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_gets_the_world_its_words_call() {
        assert_eq!(Art::of("tide-tables", "").world, "sea");
        assert_eq!(Art::of("orbit-sim", "Simulate orbits.").world, "space");
        assert_eq!(
            Art::of("patchwork", "Grow a garden of flowers").world,
            "meadow"
        );
        // A word inside another word doesn't count: "seasons" isn't the sea.
        assert_ne!(Art::of("seasons", "").world, "sea");
    }

    #[test]
    fn a_name_always_gets_the_same_art() {
        let a = Art::of("quiet-loom", "");
        let b = Art::of("quiet-loom", "");
        assert_eq!((a.world, a.palette, &a.icon), (b.world, b.palette, &b.icon));
        assert!(a.icon_bg.starts_with('#') && a.icon_bg.len() == 7);
    }

    #[test]
    fn every_world_has_good_palettes_and_glyphs() {
        for world in &WORLDS {
            assert!(
                world.palettes.iter().all(|&i| i < PALETTES.len()),
                "{}",
                world.name
            );
            for glyph in world.glyphs {
                assert_eq!(glyph.split(' ').count(), 10, "{}", world.name);
                assert!(
                    glyph.split(' ').all(|row| row.len() == 10),
                    "{}",
                    world.name
                );
                assert!(!path(glyph).is_empty());
            }
        }
        for palette in PALETTES {
            assert_eq!(palette.split(' ').count(), 6, "{palette}");
        }
    }
}
