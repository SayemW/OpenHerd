//! Keys and clicks, from crossterm's events: the same on macOS, Linux and Windows, where keys let
//! go and mouse moves are reported too.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};

use crate::ui::screen::{Key, key_of};

/// A key pressed (or let go, `kind`), with `modifiers`.
fn pressed(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Event {
    Event::Key(KeyEvent {
        code,
        modifiers,
        kind,
        state: KeyEventState::NONE,
    })
}

/// A key pressed alone.
fn press(code: KeyCode) -> Event {
    pressed(code, KeyModifiers::NONE, KeyEventKind::Press)
}

/// The mouse doing `kind` at a column and row, with `modifiers`.
fn mouse(kind: MouseEventKind, column: u16, row: u16, modifiers: KeyModifiers) -> Event {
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
        (KeyCode::Esc, Key::Esc),
        (KeyCode::F(1), Key::F1),
        (KeyCode::F(2), Key::F2),
        (KeyCode::Char(' '), Key::Space),
        (KeyCode::Char('2'), Key::Char('2')),
    ] {
        assert_eq!(key_of(&press(code)), Some(key), "{code:?}");
    }
    let ctrl_c = pressed(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
        KeyEventKind::Press,
    );
    assert_eq!(key_of(&ctrl_c), Some(Key::CtrlC));
    let ctrl_x = pressed(
        KeyCode::Char('x'),
        KeyModifiers::CONTROL,
        KeyEventKind::Press,
    );
    assert_eq!(key_of(&ctrl_x), None);
    assert_eq!(key_of(&press(KeyCode::F(3))), None);
    assert_eq!(key_of(&Event::Resize(80, 24)), None);
}

#[test]
fn windows_keys_count_once_pressed_not_let_go() {
    let up = |kind| pressed(KeyCode::Up, KeyModifiers::NONE, kind);
    assert_eq!(key_of(&up(KeyEventKind::Press)), Some(Key::Up));
    assert_eq!(key_of(&up(KeyEventKind::Repeat)), Some(Key::Up));
    assert_eq!(key_of(&up(KeyEventKind::Release)), None);
    let f2 = pressed(KeyCode::F(2), KeyModifiers::NONE, KeyEventKind::Release);
    assert_eq!(key_of(&f2), None);
}

#[test]
fn a_click_is_a_left_press_alone() {
    let none = KeyModifiers::NONE;
    let left = MouseEventKind::Down(MouseButton::Left);
    assert_eq!(
        key_of(&mouse(left, 12, 23, none)),
        Some(Key::Click { x: 12, y: 23 })
    );
    let right = MouseEventKind::Down(MouseButton::Right);
    assert_eq!(key_of(&mouse(right, 12, 23, none)), None);
    let up = MouseEventKind::Up(MouseButton::Left);
    assert_eq!(key_of(&mouse(up, 12, 23, none)), None);
    assert_eq!(key_of(&mouse(MouseEventKind::Moved, 1, 1, none)), None);
    let shifted = mouse(left, 12, 23, KeyModifiers::SHIFT);
    assert_eq!(key_of(&shifted), None);
}
