//! An agent's terminal in the window: what a program writes is drawn, and it hears what's typed.

use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect, Size};
use ratatui::style::{Color, Modifier};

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
fn shown(live: &mut Live) -> (Buffer, Option<Position>) {
    live.take_in();
    let mut buf = Buffer::empty(Rect::new(0, 0, 30, 6));
    let cursor = live.draw(&mut buf, Rect::new(3, 1, 20, 4), FULL);
    (buf, cursor)
}

#[test]
fn what_it_writes_is_drawn_in_its_place_with_its_cursor() {
    let mut live = live("printf 'one\\r\\n\\033[31mt\u{1f411}wo\\033[0m'; cat");
    assert!(soon(|| row(&shown(&mut live).0, 2).contains("wo")));
    let (buf, cursor) = shown(&mut live);
    assert!(row(&buf, 1).starts_with("   one"));
    assert_eq!(buf[(3, 2)].fg, Color::Indexed(1), "in its own colors");
    // The sheep takes two columns.
    assert_eq!(buf[(6, 2)].symbol(), "w");
    assert_eq!(cursor, Some(Position::new(8, 2)));
}

#[test]
fn its_colors_are_those_the_persons_terminal_has() {
    let mut live = live("printf '\\033[38;2;255;181;71mx\\033[48;5;20my'; cat");
    assert!(soon(|| row(&shown(&mut live).0, 1).contains("xy")));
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
    let mut live = live("printf '\\033]52;c;aGVsbG8=\\007.'; cat");
    assert!(soon(|| row(&shown(&mut live).0, 1).contains('.')));
    assert_eq!(live.copied(), ["aGVsbG8="]);
    assert!(live.copied().is_empty());
}

#[test]
fn what_isnt_a_copy_never_reaches_the_persons_terminal() {
    // U+009C ends a string in some terminals, and U+009B starts an escape.
    let mut live = live(r"printf '\033]52;c;aGk=\302\234\302\2332J\007.'; cat");
    assert!(soon(|| row(&shown(&mut live).0, 1).contains('.')));
    assert!(live.copied().is_empty());
}

#[test]
fn its_bold_dim_and_the_like_are_drawn() {
    let mut live = live(r"printf 'a\033[1;3mb\033[0;2;4;7mc\033[0md'; cat");
    assert!(soon(|| row(&shown(&mut live).0, 1).contains("abcd")));
    let (buf, _) = shown(&mut live);
    let has = |x: u16| buf[(x, 1)].modifier;
    let faint = Modifier::DIM | Modifier::UNDERLINED | Modifier::REVERSED;
    assert_eq!(
        [has(3), has(4), has(5), has(6)],
        [
            Modifier::empty(),
            Modifier::BOLD | Modifier::ITALIC,
            faint,
            Modifier::empty()
        ]
    );
}

#[test]
fn a_window_made_small_while_wide_letters_come_goes_on() {
    let began = Instant::now();
    let mut live = live(r"while :; do printf '漢字🐑漢字漢字\r\n漢'; done");
    for step in 0..120 {
        // Every size there is of these.
        let (cols, rows) = (1 + step * 7 % 40, 1 + step % 6);
        live.resize(Size::new(cols, rows));
        shown(&mut live);
        sleep(Duration::from_millis(2));
    }
    live.resize(Size::new(20, 4));
    assert!(soon(|| row(&shown(&mut live).0, 2).contains('漢')));
    assert!(!live.over());
    let took = began.elapsed();
    // Reading that much takes 12 seconds on a busy computer, in a build for tests.
    assert!(took < Duration::from_secs(60), "it had no turn: {took:?}");
}

#[test]
fn an_emoji_of_several_takes_the_columns_the_box_gives_it() {
    // As tmux writes them: a family, a thumb with a skin's color, a shrug, two flags, a heart.
    let written = "👨\r👨\u{200d}👩\r👨\u{200d}👩\u{200d}👧|👍🏽|🤷\u{200d}♂\u{fe0f}|\r\n🇫🇮🇸🇪|❤\u{fe0f}|日本|क्\u{200d}ष|";
    let mut live = live(&format!("printf '{written}'; cat"));
    assert!(soon(|| row(&shown(&mut live).0, 2).contains("ष")));
    let (buf, _) = shown(&mut live);
    let bars = |y: u16| -> Vec<u16> {
        let at = (3..23).filter(|&x| buf[(x, y)].symbol() == "|");
        at.map(|x| x - 3).collect()
    };
    assert_eq!(bars(1), [2, 5, 8]);
    assert_eq!(bars(2)[..3], [2, 5, 10]);
    assert_eq!(buf[(3, 1)].symbol(), "👨");
    assert_eq!(buf[(3, 2)].symbol(), "🇫🇮", "a flag is one letter");
}
