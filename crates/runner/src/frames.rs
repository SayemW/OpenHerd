//! What a window tells the box's `openherd box screen` on its input, in frames: a letter, how many
//! bytes follow (4 bytes, the highest first), and those bytes. Its output needs none: it's what
//! the agent's terminal shows, as a terminal gets it.

/// Keys, clicks and pastes, as a terminal sends them.
const KEYS: u8 = b'k';
/// The window's size: its columns and its rows, 2 bytes each.
const SIZE: u8 = b's';

/// What a window told.
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// Bytes to type in the terminal.
    Keys(Vec<u8>),
    /// The size it has now: columns and rows.
    Size(u16, u16),
}

/// A frame with `bytes` to type.
pub(crate) fn keys(bytes: &[u8]) -> Vec<u8> {
    frame(KEYS, bytes)
}

/// A frame with the window's size.
pub(crate) fn size(cols: u16, rows: u16) -> Vec<u8> {
    let [a, b] = cols.to_be_bytes();
    let [c, d] = rows.to_be_bytes();
    frame(SIZE, &[a, b, c, d])
}

/// A frame of one kind.
fn frame(kind: u8, bytes: &[u8]) -> Vec<u8> {
    // A paste is far below 4 GB; one that isn't is cut, not misread.
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    let mut out = vec![kind];
    out.extend(len.to_be_bytes());
    out.extend(bytes.iter().take(len as usize));
    out
}

/// The next frame on `input`; none once it ended, or holds anything else.
#[cfg(unix)]
pub(crate) fn next(input: &mut impl std::io::Read) -> Option<Told> {
    use std::io::Read;

    let mut head = [0; 5];
    input.read_exact(&mut head).ok()?;
    let [kind, len @ ..] = head;
    let len = u32::from_be_bytes(len);
    let mut bytes = Vec::new();
    let read = input.take(u64::from(len)).read_to_end(&mut bytes);
    if read.ok()? != len as usize {
        return None;
    }
    match (kind, bytes.as_slice()) {
        (KEYS, _) => Some(Told::Keys(bytes)),
        (SIZE, &[a, b, c, d]) => Some(Told::Size(
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        )),
        _ => None,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Told, keys, next, size};

    #[test]
    fn what_a_window_tells_is_read_as_it_was_told() {
        let paste = "é\n".repeat(50_000);
        let all = [keys(b"hi"), size(120, 30), keys(paste.as_bytes())].concat();
        let mut input = all.as_slice();
        assert_eq!(next(&mut input), Some(Told::Keys(b"hi".to_vec())));
        assert_eq!(next(&mut input), Some(Told::Size(120, 30)));
        assert_eq!(next(&mut input), Some(Told::Keys(paste.into_bytes())));
        assert_eq!(next(&mut input), None, "the window closed");
    }

    #[test]
    fn a_frame_cut_short_or_unknown_ends_it() {
        assert_eq!(next(&mut &keys(b"hello")[..7]), None);
        assert_eq!(next(&mut &b"x\0\0\0\x01a"[..]), None);
        assert_eq!(next(&mut &b"s\0\0\0\x01a"[..]), None);
    }
}
