//! What kind of picture a file is, by its first bytes, whatever its name says.

/// The type of the picture `bytes`: PNG, JPEG, GIF or WebP, or `None` for anything else.
pub(super) fn of(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()) {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        assert_eq!(of(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), Some("image/png"));
        assert_eq!(of(&[0xff, 0xd8, 0xff, 0xe0, 0, 0x10]), Some("image/jpeg"));
        assert_eq!(of(b"GIF89a\x01\0\x01\0"), Some("image/gif"));
        assert_eq!(of(b"GIF87a\x01\0\x01\0"), Some("image/gif"));
        assert_eq!(of(b"RIFF\x24\0\0\0WEBPVP8 "), Some("image/webp"));
    }

    #[test]
    fn anything_else_is_not_a_picture() {
        for bytes in [
            b"".as_slice(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            b"<html><script>alert(1)</script>",
            b"\x89PNG",
            b"RIFF\x24\0\0\0WAVEfmt ",
            b"RIFF",
            b"GIF90a",
            b"BM\x36\0\0\0",
        ] {
            assert_eq!(of(bytes), None, "{bytes:?}");
        }
    }
}
