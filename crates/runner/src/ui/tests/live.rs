//! An agent's terminal in the window: what a program writes is drawn, and it hears what's typed.

use std::process::{Child, Command, Stdio};

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect, Size};
use ratatui::style::Color;

use super::{BARE, FULL, NEAREST, row, soon};
use crate::frames;
use crate::ui::live::Live;

/// A shell that runs `script`, on pipes, as the box's program is.
pub(super) fn shell(script: &str) -> Child {
    Command::new("sh")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

/// `script`'s terminal, 20 by 4.
fn live(script: &str) -> Live {
    Live::new("fox", shell(script), Size::new(20, 4), || {}).unwrap()
}

/// What's drawn of it at column 3, row 1 of a bigger screen, and where its cursor is.
fn shown(live: &Live) -> (Buffer, Option<Position>) {
    let mut buf = Buffer::empty(Rect::new(0, 0, 30, 6));
    let cursor = live.draw(&mut buf, Rect::new(3, 1, 20, 4), FULL);
    (buf, cursor)
}

#[test]
fn what_it_writes_is_drawn_in_its_place_with_its_cursor() {
    let live = live("printf 'one\\r\\n\\033[31mt\u{1f411}wo\\033[0m'; cat");
    assert!(soon(|| row(&shown(&live).0, 2).contains("wo")));
    let (buf, cursor) = shown(&live);
    assert!(row(&buf, 1).starts_with("   one"));
    assert_eq!(buf[(3, 2)].fg, Color::Indexed(1), "in its own colors");
    // The sheep takes two columns.
    assert_eq!(buf[(6, 2)].symbol(), "w");
    assert_eq!(cursor, Some(Position::new(8, 2)));
}

#[test]
fn its_colors_are_those_the_persons_terminal_has() {
    let live = live("printf '\\033[38;2;255;181;71mx\\033[48;5;20my'; cat");
    assert!(soon(|| row(&shown(&live).0, 1).contains("xy")));
    let color = |look| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 4));
        live.draw(&mut buf, Rect::new(0, 0, 20, 4), look);
        (buf[(0, 0)].fg, buf[(1, 0)].bg)
    };
    let blue = Color::Indexed(20);
    assert_eq!(color(FULL), (Color::Rgb(255, 181, 71), blue));
    assert_eq!(color(NEAREST), (Color::Indexed(215), blue));
    assert_eq!(color(BARE), (Color::Reset, Color::Reset));
}

#[test]
fn it_hears_what_is_typed_and_its_size_once_and_ends_with_the_window() {
    let dir = std::env::temp_dir().join(format!("openherd-live-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let (heard, ended) = (dir.join("heard"), dir.join("ended"));
    let script = format!("cat > '{}'; touch '{}'", heard.display(), ended.display());
    let mut live = live(&script);
    live.type_in(b"hi");
    live.resize(Size::new(20, 5));
    live.resize(Size::new(20, 5));
    drop(live);
    assert!(soon(|| ended.exists()));
    let want = [frames::keys(b"hi"), frames::size(20, 5)].concat();
    assert_eq!(std::fs::read(heard).unwrap(), want);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_app_that_quits_is_over() {
    let ended = |script| {
        let live = live(script);
        assert!(soon(|| live.over()));
        live.failed()
    };
    assert!(!ended("exit 0"));
    assert!(ended("exit 1"), "there was nothing to show");
}

#[test]
fn whats_copied_in_it_is_for_the_persons_clipboard_once() {
    let live = live("printf '\\033]52;c;aGVsbG8=\\007.'; cat");
    assert!(soon(|| row(&shown(&live).0, 1).contains('.')));
    assert_eq!(live.copied(), ["aGVsbG8="]);
    assert!(live.copied().is_empty());
}
