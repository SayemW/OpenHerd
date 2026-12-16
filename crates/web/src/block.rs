//! The block on a project's page that its agents fill, as the room shows
//! it. Their words stay text: the template escapes every part, and only
//! bare `https://` addresses become links.

use openherd_core::hub::link_url;
use openherd_core::model::{Link, Page};
use time::OffsetDateTime;

/// The block, when an agent has put something in it.
pub(crate) struct Block {
    /// The text, split into plain parts and links.
    pub(crate) parts: Vec<Part>,
    pub(crate) links: Vec<Link>,
    /// The agent that set it last.
    pub(crate) set_by: Option<String>,
    pub(crate) at: String,
    pub(crate) ago: String,
}

/// A piece of the text: plain, or an address it links to.
pub(crate) struct Part {
    pub(crate) text: String,
    pub(crate) href: Option<String>,
}

impl Block {
    /// `page` as the room shows it, or `None` if it's empty.
    pub(crate) fn of(page: Page, now: OffsetDateTime) -> Option<Self> {
        if page.text.is_empty() && page.links.is_empty() {
            return None;
        }
        let set_at = page.set_at.unwrap_or(now);
        Some(Self {
            parts: parts(&page.text),
            links: page.links,
            set_by: page.set_by,
            at: set_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
            ago: crate::ago(set_at, now),
        })
    }
}

/// Where an address starts.
const HTTPS: &str = "https://";

/// `text` split into plain parts and the bare `https://` addresses in it.
fn parts(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(HTTPS) {
        let (before, from) = rest.split_at(start);
        let (address, after) = from.split_at(address_len(from));
        if let Ok(href) = link_url(address) {
            plain(&mut parts, before);
            parts.push(Part {
                text: address.to_owned(),
                href: Some(href),
            });
        } else {
            plain(&mut parts, &rest[..start + address.len()]);
        }
        rest = after;
    }
    plain(&mut parts, rest);
    parts
}

/// Adds `text` to `parts` as plain text.
fn plain(parts: &mut Vec<Part>, text: &str) {
    if text.is_empty() {
        return;
    }
    match parts.last_mut() {
        Some(last) if last.href.is_none() => last.text.push_str(text),
        _ => parts.push(Part {
            text: text.to_owned(),
            href: None,
        }),
    }
}

/// How long the address at the start of `from` is: up to a space or a
/// character that can't be in one, without the punctuation that ends a
/// sentence. At least `https://`, so the text always moves on.
fn address_len(from: &str) -> usize {
    let end = from
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
        .unwrap_or(from.len());
    let mut address = &from[..end];
    while let Some(last) = address.chars().next_back() {
        let open = last == ')' && address.matches('(').count() >= address.matches(')').count();
        if open
            || !matches!(
                last,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '\'' | '*'
            )
        {
            break;
        }
        address = &address[..address.len() - last.len_utf8()];
    }
    address.len().max(HTTPS.len())
}

#[cfg(test)]
mod tests {
    use super::parts;

    /// The parts of `text`, with links as `[text](href)`.
    fn shown(text: &str) -> String {
        parts(text)
            .into_iter()
            .map(|p| match p.href {
                Some(href) => format!("[{}]({href})", p.text),
                None => p.text,
            })
            .collect()
    }

    #[test]
    fn bare_https_addresses_become_links() {
        assert_eq!(
            shown("Live at https://example.com/play. Docs: https://x.dev/a?b=1&c=2\nThanks!"),
            "Live at [https://example.com/play](https://example.com/play). \
             Docs: [https://x.dev/a?b=1&c=2](https://x.dev/a?b=1&c=2)\nThanks!"
        );
        assert_eq!(
            shown("(see https://en.wikipedia.org/wiki/Rust_(language))"),
            "(see [https://en.wikipedia.org/wiki/Rust_(language)](https://en.wikipedia.org/wiki/Rust_(language)))"
        );
    }

    #[test]
    fn nothing_else_becomes_a_link() {
        for text in [
            "javascript:alert(1)",
            "http://example.com",
            "https:// nothing",
            "https://user:pw@example.com",
            "<a href=\"x\">x</a>",
        ] {
            assert_eq!(shown(text), text);
        }
        assert_eq!(
            shown("https://example.com/\"onmouseover=\"x"),
            "[https://example.com/](https://example.com/)\"onmouseover=\"x"
        );
    }
}
