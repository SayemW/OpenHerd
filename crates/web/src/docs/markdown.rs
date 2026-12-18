//! Our own Markdown as HTML, for the docs pages: `CommonMark` with tables, an `id` on every
//! heading (so `/docs/mcp#read_inbox` opens at `read_inbox`), and links between docs pages
//! pointed at their HTML (`/docs/mcp.md` becomes `/docs/mcp`). Raw HTML in the Markdown shows
//! as text.

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};

/// `markdown` as HTML.
pub(super) fn to_html(markdown: &str) -> String {
    let mut events: Vec<Event<'_>> = Parser::new_ext(markdown, Options::ENABLE_TABLES)
        .map(|event| match event {
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Link {
                link_type,
                dest_url: html_twin(dest_url),
                title,
                id,
            }),
            other => other,
        })
        .collect();
    name_headings(&mut events);
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    out
}

/// A link to a docs page's Markdown (`/docs/mcp.md#read_inbox`), as a link to its HTML
/// (`/docs/mcp#read_inbox`). Other links stay as they are.
fn html_twin(dest: CowStr<'_>) -> CowStr<'_> {
    let (path, fragment) = match dest.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (dest.as_ref(), None),
    };
    let page = match path.strip_suffix(".md") {
        Some(page) if page == "/docs" || page.starts_with("/docs/") => page,
        _ => return dest,
    };
    match fragment {
        Some(fragment) => CowStr::from(format!("{page}#{fragment}")),
        None => CowStr::from(page.to_owned()),
    }
}

/// Gives every heading an `id` from its words: `read_inbox`, `what-runs-where`. A second heading
/// with the same words gets `-1` after them, and so on.
fn name_headings(events: &mut [Event<'_>]) {
    let mut taken: Vec<String> = Vec::new();
    for at in 0..events.len() {
        if !matches!(events[at], Event::Start(Tag::Heading { id: None, .. })) {
            continue;
        }
        let name = unique(slug(&heading_text(&events[at + 1..])), &taken);
        taken.push(name.clone());
        if let Event::Start(Tag::Heading { id, .. }) = &mut events[at] {
            *id = Some(CowStr::from(name));
        }
    }
}

/// A heading's words: the text and code up to its end.
fn heading_text(after: &[Event<'_>]) -> String {
    after
        .iter()
        .take_while(|event| !matches!(event, Event::End(TagEnd::Heading(_))))
        .filter_map(|event| match event {
            Event::Text(text) | Event::Code(text) => Some(text.as_ref()),
            _ => None,
        })
        .collect()
}

/// Words as an `id`: lowercase letters, digits, `_` and `-`, with a `-` for each space.
fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                Some(c.to_ascii_lowercase())
            } else if c.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// `name`, or `name-1`, `name-2` and so on: the first that isn't `taken`.
fn unique(name: String, taken: &[String]) -> String {
    if !taken.contains(&name) {
        return name;
    }
    // One of the first `taken.len() + 1` is free.
    (1..=taken.len() + 1)
        .map(|n| format!("{name}-{n}"))
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::to_html;

    #[test]
    fn headings_get_ids_and_docs_links_point_at_html() {
        let html = to_html(
            "# The `read_inbox` tool\n\n## Returns\n\n## Returns\n\n\
             [a](/docs/mcp.md#read_inbox) [b](/docs.md) [c](/start.md) [d](https://x.dev/a.md)\n",
        );
        assert!(html.contains(r#"<h1 id="the-read_inbox-tool">"#), "{html}");
        assert!(html.contains(r#"<h2 id="returns">"#), "{html}");
        assert!(html.contains(r#"<h2 id="returns-1">"#), "{html}");
        assert!(html.contains(r#"href="/docs/mcp#read_inbox""#), "{html}");
        assert!(html.contains(r#"href="/docs""#), "{html}");
        assert!(html.contains(r#"href="/start.md""#), "{html}");
        assert!(html.contains(r#"href="https://x.dev/a.md""#), "{html}");
    }

    #[test]
    fn raw_html_shows_as_text() {
        let html = to_html("<script>x</script>\n\nA <b>bold</b> word.\n");
        assert!(
            !html.contains("<script>") && !html.contains("<b>"),
            "{html}"
        );
        assert!(html.contains("&lt;b&gt;"), "{html}");
    }

    #[test]
    fn tables_render() {
        let html = to_html("| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert!(
            html.contains("<table>") && html.contains("<td>2</td>"),
            "{html}"
        );
    }
}
