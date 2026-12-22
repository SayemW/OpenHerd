//! What ratatui draws to the terminal, with what's behind an emoji in its place.
//!
//! Some terminals show an emoji like ⚠️ in one column, others in two. For the first, ratatui has
//! the column behind it cleared, but after the emoji: in the others that blank comes a column late,
//! and what follows on the line with it. So it's cleared before, as ratatui's own fix does
//! (<https://github.com/ratatui/ratatui/pull/2839>): once that's released, this can go.

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use unicode_width::UnicodeWidthStr;

/// A cell to draw, at a column and row.
type At<'a> = (u16, u16, &'a Cell);

/// Draws through another backend.
#[derive(Debug)]
pub(crate) struct Drawn<B>(pub(crate) B);

/// `cells` as they're to be drawn: the column behind an emoji before the emoji.
fn in_order<'a>(cells: impl Iterator<Item = At<'a>>) -> Vec<At<'a>> {
    let mut cells: Vec<_> = cells.collect();
    for i in 1..cells.len() {
        let ((x, y, cell), (next, row, _)) = (cells[i - 1], cells[i]);
        if row == y && next == x + 1 && cell.symbol().width() > 1 {
            cells.swap(i - 1, i);
        }
    }
    cells
}

impl<B: Backend> Backend for Drawn<B> {
    type Error = B::Error;

    fn draw<'a, I: Iterator<Item = At<'a>>>(&mut self, content: I) -> Result<(), B::Error> {
        self.0.draw(in_order(content).into_iter())
    }

    fn append_lines(&mut self, n: u16) -> Result<(), B::Error> {
        self.0.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), B::Error> {
        self.0.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), B::Error> {
        self.0.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, B::Error> {
        self.0.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, at: P) -> Result<(), B::Error> {
        self.0.set_cursor_position(at)
    }

    fn clear(&mut self) -> Result<(), B::Error> {
        self.0.clear()
    }

    fn clear_region(&mut self, what: ClearType) -> Result<(), B::Error> {
        self.0.clear_region(what)
    }

    fn size(&self) -> Result<Size, B::Error> {
        self.0.size()
    }

    fn window_size(&mut self) -> Result<WindowSize, B::Error> {
        self.0.window_size()
    }

    fn flush(&mut self) -> Result<(), B::Error> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Buffer;

    use super::in_order;

    #[test]
    fn the_column_behind_an_emoji_is_cleared_before_it() {
        let before = Buffer::with_lines(["abcdefghi"]);
        let after = Buffer::with_lines(["⚠\u{fe0f}日x \u{1f44d}."]);
        let cells = before.diff(&after);
        let order: Vec<_> = in_order(cells.into_iter())
            .iter()
            .map(|(x, _, cell)| (*x, cell.symbol()))
            .collect();
        let right = [
            (1, " "),
            (0, "⚠\u{fe0f}"),
            (2, "日"),
            (4, "x"),
            (5, " "),
            (6, "\u{1f44d}"),
            (8, "."),
        ];
        assert_eq!(order, right);
    }
}
