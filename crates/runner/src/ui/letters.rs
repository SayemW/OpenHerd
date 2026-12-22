//! "OpenHerd" in the site's pixel letters, over the list. Like the sheep, each pixel is a space on
//! a color, a column by a row: a cell is about twice as tall as it's wide, so a stroke is two
//! columns or one row. (Half blocks would draw finer letters, but the Mac's Terminal leaves gaps
//! around them.)

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::look::INK;

/// The letters: `#` is a pixel.
const LETTERS: [&str; 11] = [
    "#####                  ",
    "## ## ####   ###  #### ",
    "## ## ## ## ## ## ## ##",
    "## ## ## ## ###   ## ##",
    "##### ####   #### ## ##",
    "      ##               ",
    "## ##                ##",
    "## ##  ###  ## ##  ####",
    "##### ## ## ####  ## ##",
    "## ## ###   ##    ## ##",
    "## ##  #### ##     ####",
];

/// The letters, as lines.
pub(crate) fn letters() -> Vec<Line<'static>> {
    let piece = |same: &[u8]| {
        let style = match same {
            [b'#', ..] => Style::new().bg(INK),
            _ => Style::new(),
        };
        Span::styled(" ".repeat(same.len()), style)
    };
    LETTERS
        .iter()
        .map(|row| row.as_bytes().chunk_by(|a, b| a == b).map(piece).collect())
        .collect()
}
