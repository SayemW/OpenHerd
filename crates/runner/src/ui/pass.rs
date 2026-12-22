//! Keys, clicks and pastes on their way to an agent's terminal: the bytes a terminal sends for
//! them.

use termina::Event;
use terminput::{Encoding, KeyEvent, KeyModifiers, KittyFlags};

/// Room for the longest key or click.
const ROOM: usize = 64;

/// What a terminal sends for `event`, if anything.
pub(crate) fn bytes(event: Event) -> Option<Vec<u8>> {
    let event = terminput_termina::to_terminput(event).ok()?;
    let how = match &event {
        terminput::Event::Key(k) => encoding(k),
        _ => Encoding::Xterm,
    };
    encoded(&event, how)
}

/// `event` in one encoding.
fn encoded(event: &terminput::Event, how: Encoding) -> Option<Vec<u8>> {
    let mut buf = vec![0; ROOM + event.as_paste().map_or(0, str::len)];
    let n = event.encode(&mut buf, how).ok()?;
    buf.truncate(n);
    Some(buf)
}

/// How to send a key: as every program reads it, unless that loses the keys held with it
/// (Shift+Enter would be Enter). Then as kitty does, which the box's terminal (tmux) reads too.
fn encoding(key: &KeyEvent) -> Encoding {
    let with = |modifiers| {
        let key = KeyEvent { modifiers, ..*key };
        encoded(&terminput::Event::Key(key), Encoding::Xterm)
    };
    let held = key.modifiers;
    if held.is_empty() || with(held) != with(KeyModifiers::NONE) {
        Encoding::Xterm
    } else {
        Encoding::Kitty(KittyFlags::DISAMBIGUATE_ESCAPE_CODES)
    }
}
