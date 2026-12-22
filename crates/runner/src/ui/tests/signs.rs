//! Signs of two columns on an agent's screen: what tmux writes over them, and what a console that
//! shows a flag as two letters is left with.

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use unicode_width::UnicodeWidthChar;

use super::FULL;
use crate::ui::drawn::{behind_signs, in_order};
use crate::ui::joined::Joined;
use crate::ui::live::draw_screen;

/// What a sign's second column holds.
const BEHIND: char = '<';

/// A console that shows each character by itself, one after the other: a flag is two letters, and
/// what makes an emoji of a sign has a column too, as in Windows' classic one.
struct Console {
    cells: Vec<Vec<char>>,
}

impl Console {
    fn new(area: Rect) -> Self {
        let row = vec![' '; area.width.into()];
        Self {
            cells: vec![row; area.height.into()],
        }
    }

    /// Writes `cells`, each from its own column.
    fn draw(&mut self, cells: Vec<(u16, u16, &Cell)>) {
        for (x, y, cell) in cells {
            let mut x = usize::from(x);
            for c in cell.symbol().chars() {
                let cols = c.width().unwrap_or(0).max(1);
                self.put(&mut x, y.into(), c, cols);
            }
        }
    }

    /// Writes `c` at `x`. Half of a sign that's written over is gone whole.
    fn put(&mut self, x: &mut usize, y: usize, c: char, cols: usize) {
        let row = &mut self.cells[y];
        if row[*x] == BEHIND {
            row[*x - 1] = ' ';
        }
        if row.get(*x + cols) == Some(&BEHIND) {
            row[*x + cols] = ' ';
        }
        row[*x] = c;
        if cols == 2 {
            row[*x + 1] = BEHIND;
        }
        *x += cols;
    }
}

/// An agent's screen, on that console.
struct Seen {
    joined: Joined,
    screen: vt100::Parser,
    drawn: Buffer,
    console: Console,
}

impl Seen {
    fn new(cols: u16, rows: u16) -> Self {
        let drawn = Buffer::empty(Rect::new(0, 0, cols, rows));
        let size = |n: u16| n.try_into().unwrap();
        Self {
            joined: Joined::default(),
            screen: vt100::Parser::new(size(rows), size(cols), 0),
            console: Console::new(drawn.area),
            drawn,
        }
    }

    /// Takes in what tmux writes, and draws it. The console has then what one that's drawn on for
    /// the first time has: nothing is left of what was there.
    fn takes(&mut self, bytes: &str) {
        self.screen.process(&self.joined.alone(bytes.as_bytes()));
        let area = self.drawn.area;
        let mut buf = Buffer::empty(area);
        draw_screen(self.screen.screen(), &mut buf, area, FULL);
        behind_signs(&mut buf);
        let cells = self.drawn.diff(&buf);
        self.console.draw(in_order(cells.into_iter()));
        let mut fresh = Console::new(area);
        let all = Buffer::empty(area);
        fresh.draw(in_order(all.diff(&buf).into_iter()));
        assert_eq!(self.console.cells, fresh.cells, "after {bytes:?}");
        self.drawn = buf;
    }

    /// A row as the console has it.
    fn row(&self, y: usize) -> String {
        self.console.cells[y].iter().collect()
    }
}

/// Signs of two columns: a flag, an emoji, two that are one with what's after them, a thumb with
/// its skin's color, a family and a Chinese letter.
const SIGNS: [&str; 7] = [
    "\u{1f1eb}\u{1f1ee}",
    "\u{1f600}",
    "\u{2764}\u{fe0f}",
    "\u{26a0}\u{fe0f}",
    "\u{1f44d}\u{1f3fd}",
    "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
    "\u{6f22}",
];

#[test]
fn a_sign_thats_written_over_leaves_nothing() {
    for sign in SIGNS {
        // tmux writes the one column that's new, and counts on the other being cleared with it.
        let mut seen = Seen::new(12, 1);
        seen.takes(&format!("abcdef{sign}|zz"));
        seen.takes("\x1b[1;7Hó");
        assert_eq!(seen.row(0), "abcdefó |zz ");
        seen.takes(&format!("\x1b[1;7H{sign}"));
        seen.takes("\x1b[1;8Hx");
        assert_eq!(seen.row(0), "abcdef x|zz ");
        // A sign a column before it, and one a column after.
        for at in [6, 8, 7] {
            seen.takes(&format!("\x1b[1;{at}H{sign}"));
        }
    }
}

#[test]
fn signs_that_scroll_leave_nothing() {
    let mut seen = Seen::new(12, 5);
    for sign in SIGNS {
        seen.takes(&format!("\x1b[5;1H\r\nabcdef{sign}|zz"));
        seen.takes("\r\ná é í ó ú ñ");
        assert_eq!(seen.row(4), "á é í ó ú ñ ");
    }
    for _ in SIGNS {
        seen.takes("\x1b[H\x1bMá é í ó ú ñ");
        assert_eq!(seen.row(0), "á é í ó ú ñ ");
    }
}
