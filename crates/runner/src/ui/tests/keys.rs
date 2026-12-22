//! Keys and clicks, from termina's events: the same on macOS, Linux and Windows, where keys let
//! go and mouse moves are reported too. And what an agent's terminal gets for them.

use termina::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyEventState, Modifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use termina::{Event, WindowSize};

use crate::ui::input::{Answer, Halves, types};
use crate::ui::pass::bytes;
use crate::ui::screen::{Key, key_of};

/// A key pressed (or let go, `kind`), with `modifiers`.
fn pressed(code: KeyCode, modifiers: Modifiers, kind: KeyEventKind) -> Event {
    Event::Key(KeyEvent {
        code,
        modifiers,
        kind,
        state: KeyEventState::NONE,
    })
}

/// A key pressed with `modifiers`.
fn press(code: KeyCode, modifiers: Modifiers) -> Event {
    pressed(code, modifiers, KeyEventKind::Press)
}

/// The mouse doing `kind` at a column and row, with `modifiers`.
pub(super) fn mouse(kind: MouseEventKind, column: u16, row: u16, modifiers: Modifiers) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers,
    })
}

#[test]
fn the_keys_the_runner_acts_on() {
    for (code, key) in [
        (KeyCode::Up, Key::Up),
        (KeyCode::Down, Key::Down),
        (KeyCode::Enter, Key::Enter),
        (KeyCode::Escape, Key::Esc),
        (KeyCode::Function(1), Key::F1),
        (KeyCode::Char(' '), Key::Space),
        (KeyCode::Char('2'), Key::Char('2')),
    ] {
        assert_eq!(key_of(&press(code, Modifiers::NONE)), Some(key), "{code:?}");
    }
    let ctrl = |c| key_of(&press(KeyCode::Char(c), Modifiers::CONTROL));
    assert_eq!(ctrl('c'), Some(Key::CtrlC));
    assert_eq!(ctrl('x'), None);
    let f3 = press(KeyCode::Function(3), Modifiers::NONE);
    assert_eq!(key_of(&f3), None);
    let resized = Event::WindowResized(WindowSize {
        cols: 80,
        rows: 24,
        pixel_width: None,
        pixel_height: None,
    });
    assert_eq!(key_of(&resized), None);
}

#[test]
fn windows_keys_count_once_pressed_not_let_go() {
    let up = |kind| key_of(&pressed(KeyCode::Up, Modifiers::NONE, kind));
    assert_eq!(up(KeyEventKind::Press), Some(Key::Up));
    assert_eq!(up(KeyEventKind::Repeat), Some(Key::Up));
    assert_eq!(up(KeyEventKind::Release), None);
}

#[test]
fn a_click_is_a_left_press_alone() {
    let none = Modifiers::NONE;
    let left = MouseEventKind::Down(MouseButton::Left);
    assert_eq!(
        key_of(&mouse(left, 12, 23, none)),
        Some(Key::Click { x: 12, y: 23 })
    );
    for kind in [
        MouseEventKind::Down(MouseButton::Right),
        MouseEventKind::Up(MouseButton::Left),
        MouseEventKind::Moved,
    ] {
        assert_eq!(key_of(&mouse(kind, 12, 23, none)), None);
    }
    assert_eq!(key_of(&mouse(left, 12, 23, Modifiers::SHIFT)), None);
}

#[test]
fn an_agents_terminal_gets_keys_as_a_terminal_sends_them() {
    let (none, shift, ctrl) = (Modifiers::NONE, Modifiers::SHIFT, Modifiers::CONTROL);
    for (code, held, want) in [
        (KeyCode::Char('a'), none, "a"),
        (KeyCode::Char('é'), none, "é"),
        (KeyCode::Enter, none, "\r"),
        (KeyCode::Escape, none, "\x1b"),
        (KeyCode::Backspace, none, "\x7f"),
        (KeyCode::Tab, none, "\t"),
        (KeyCode::Up, none, "\x1b[A"),
        (KeyCode::Char('c'), ctrl, "\x03"),
        // Told apart from Enter: agents' apps start a new line with it.
        (KeyCode::Enter, shift, "\x1b[13;2u"),
    ] {
        let got = bytes(press(code, held)).unwrap();
        assert_eq!(String::from_utf8_lossy(&got), want, "{code:?} {held:?}");
    }
}

#[test]
fn an_agents_terminal_gets_a_paste_whole_and_clicks_where_they_are() {
    let text = "one\ntwo\n".repeat(20_000);
    let got = bytes(Event::Paste(text.clone())).unwrap();
    let got = String::from_utf8(got).unwrap();
    assert!(got.starts_with("\x1b[200~") && got.ends_with("\x1b[201~"));
    assert_eq!(got.len(), text.len() + 12);
    let left = MouseEventKind::Down(MouseButton::Left);
    let got = bytes(mouse(left, 4, 2, Modifiers::NONE)).unwrap();
    assert_eq!(String::from_utf8_lossy(&got), "\x1b[<0;5;3M");
}

#[test]
fn an_emoji_read_in_two_halves_is_one_letter() {
    let units: Vec<u16> = "a😀é".encode_utf16().collect();
    let mut halves = Halves::default();
    let letters: Vec<String> = units.iter().map(|u| halves.letters([*u])).collect();
    assert_eq!(letters, ["a", "", "😀", "é"], "as they come");
    assert_eq!(halves.letters(units), "a😀é", "and all at once");
    // Half a letter alone is none, and what's after it stays.
    assert_eq!(halves.letters([0xD83D]), "");
    assert_eq!(halves.letters([u16::from(b'x')]), "\u{fffd}x");
}

#[test]
fn an_emoji_pasted_in_the_classic_console_is_typed() {
    let (alt, four, shift) = (0x12, 0x64, 0x10);
    // "a😀b" as that console gives it: whether the key goes down, which, its place, its letter.
    let mut keys = vec![
        (true, 0x41, 0x1e, 'a' as u16),
        (false, 0x41, 0x1e, 'a' as u16),
    ];
    for half in "😀".encode_utf16() {
        keys.extend([
            (true, alt, 0x38, 0),
            (true, four, 0x4b, 0),
            (false, four, 0x4b, 0),
            (false, alt, 0x38, half),
        ]);
    }
    keys.extend([(true, shift, 0x2a, 0), (false, shift, 0x2a, 0)]);
    keys.extend([
        (true, 0x42, 0x30, 'b' as u16),
        (false, 0x42, 0x30, 'b' as u16),
    ]);
    let typed = keys.into_iter().filter(|k| types(k.0, k.1, k.2, k.3));
    assert_eq!(Halves::default().letters(typed.map(|k| k.3)), "a😀b");
    assert!(types(true, 0, 0, 0), "Ctrl+Space, as the terminal sends it");
}

#[test]
fn the_consoles_answer_ends_the_reading_once_its_whole() {
    let read = |text: &str| {
        let mut answer = Answer::default();
        text.encode_utf16().position(|unit| answer.ends(unit))
    };
    assert_eq!(read("\x1b[0n"), Some(3), "not at its first letter");
    assert_eq!(read("ab\x1b[0ncd"), Some(5), "keys around it aren't it");
    assert_eq!(read("\x1b\x1b[0\x1b[0n"), Some(7), "nor is a start of it");
    assert_eq!(read("\x1b[A0n"), None);
}
