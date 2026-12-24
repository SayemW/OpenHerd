//! GitHub's rendering of a README, cleaned again for our page. GitHub sanitizes it already;
//! this keeps only what a README shows (text, links, images, tables, task lists, alerts, code
//! colours, collapsed sections, pictures for dark and light), so nothing in a repository can run
//! script or restyle the page. Links and images that point into the repository go to GitHub.

use std::borrow::Cow;

use ammonia::{Builder, UrlRelative};

/// The classes GitHub's renderer uses that our CSS styles. A class is kept if it starts with one.
const CLASSES: [&str; 7] = [
    "markdown-alert",
    "markdown-heading",
    "heading-element",
    "highlight",
    "pl-",
    "task-list-item",
    "contains-task-list",
];

/// The prefix GitHub gives the ids in a README, so they can't clash with the page's own.
const ID_PREFIX: &str = "user-content-";

/// Cleans `html`, GitHub's rendering of the README in `folder` (like `/docs`, or nothing for the
/// top one) of `repo` (`owner/name`).
pub(super) fn clean(html: &str, repo: &str, folder: &str) -> String {
    let at = At {
        repo: repo.to_owned(),
        folder: folder.to_owned(),
    };
    Builder::default()
        .add_tags(["picture", "source", "input"])
        .add_generic_attributes(["align", "class", "id", "dir"])
        .add_tag_attributes("source", ["srcset", "media", "type"])
        .add_tag_attributes("input", ["type", "checked"])
        .set_tag_attribute_value("input", "disabled", "")
        .url_schemes(["http", "https", "mailto"].into())
        .url_relative(UrlRelative::PassThrough)
        .link_rel(Some("nofollow ugc noopener noreferrer"))
        .attribute_filter(move |element, attribute, value| keep(&at, element, attribute, value))
        .clean(html)
        .to_string()
}

/// Where a README is: its links to files are from there.
struct At {
    repo: String,
    folder: String,
}

/// What to keep of `attribute` on `element`: `None` drops it.
fn keep<'u>(at: &At, element: &str, attribute: &str, value: &'u str) -> Option<Cow<'u, str>> {
    match attribute {
        "class" => classes(value),
        "id" => value.starts_with(ID_PREFIX).then_some(Cow::Borrowed(value)),
        "type" if element == "input" => (value == "checkbox").then_some(Cow::Borrowed(value)),
        "href" | "src" | "cite" => Some(absolute(at, element, value)),
        "srcset" => Some(Cow::Owned(srcset(at, value))),
        _ => Some(Cow::Borrowed(value)),
    }
}

/// The classes in `value` that our CSS styles, or `None` for none.
fn classes(value: &str) -> Option<Cow<'_, str>> {
    let kept: Vec<&str> = value
        .split_whitespace()
        .filter(|class| CLASSES.iter().any(|prefix| class.starts_with(prefix)))
        .collect();
    (!kept.is_empty()).then(|| Cow::Owned(kept.join(" ")))
}

/// `url` as an address that works from our page. A link to a heading goes to its id; a path in
/// the repository goes to GitHub: a file's page for a link, its bytes for an image.
fn absolute<'u>(at: &At, element: &str, url: &'u str) -> Cow<'u, str> {
    let url = url.trim();
    if let Some(heading) = url.strip_prefix('#') {
        return if heading.is_empty() || heading.starts_with(ID_PREFIX) {
            Cow::Borrowed(url)
        } else {
            Cow::Owned(format!("#{ID_PREFIX}{heading}"))
        };
    }
    if url.contains("://") || url.starts_with("mailto:") {
        return Cow::Borrowed(url);
    }
    if let Some(rest) = url.strip_prefix("//") {
        return Cow::Owned(format!("https://{rest}"));
    }
    if url.starts_with('/') {
        return Cow::Owned(format!("https://github.com{url}"));
    }
    let path = url.trim_start_matches("./");
    let kind = if matches!(element, "img" | "source") {
        "raw"
    } else {
        "blob"
    };
    let At { repo, folder } = at;
    Cow::Owned(format!(
        "https://github.com/{repo}/{kind}/HEAD{folder}/{path}"
    ))
}

/// A `srcset`, with each image's address made [`absolute`].
fn srcset(at: &At, value: &str) -> String {
    value
        .split(',')
        .map(|candidate| {
            let candidate = candidate.trim();
            let (url, size) = candidate.split_once(' ').unwrap_or((candidate, ""));
            format!("{} {size}", absolute(at, "source", url))
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::clean;

    const REPO: &str = "octocat/hello";

    #[test]
    fn script_and_handlers_go() {
        let html = clean(
            r#"<p onclick="x()">Hi<script>alert(1)</script><img src="x.png" onerror="y()"></p><a href="javascript:alert(1)">a</a><style>p{}</style><iframe src="https://e.com"></iframe>"#,
            REPO,
            "",
        );
        for gone in [
            "script",
            "onclick",
            "onerror",
            "javascript:",
            "style",
            "iframe",
        ] {
            assert!(!html.contains(gone), "{gone}: {html}");
        }
        assert!(html.contains("Hi"));
    }

    #[test]
    fn what_a_readme_shows_stays() {
        let html = clean(
            r#"<div class="markdown-alert markdown-alert-warning position-relative"><p class="markdown-alert-title">Warning</p></div><p align="center"><img src="docs/logo.png" width="120"></p><ul class="contains-task-list"><li class="task-list-item"><input type="checkbox" class="task-list-item-checkbox" checked> done</li></ul><details><summary>More</summary>Hidden</details><div class="highlight highlight-source-rust"><pre><span class="pl-k">fn</span></pre></div><table><tr><td align="right">1</td></tr></table>"#,
            REPO,
            "",
        );
        assert!(
            html.contains(r#"class="markdown-alert markdown-alert-warning""#),
            "{html}"
        );
        assert!(html.contains(r#"align="center""#), "{html}");
        assert!(
            html.contains(r#"src="https://github.com/octocat/hello/raw/HEAD/docs/logo.png""#),
            "{html}"
        );
        assert!(
            html.contains("checked") && html.contains("disabled"),
            "{html}"
        );
        assert!(
            html.contains("<details>") && html.contains("<summary>"),
            "{html}"
        );
        assert!(html.contains(r#"<span class="pl-k">"#), "{html}");
        assert!(html.contains(r#"<td align="right">"#), "{html}");
    }

    #[test]
    fn links_go_to_github_and_headings() {
        let html = clean(
            r##"<a href="CONTRIBUTING.md">c</a><a href="/octocat/hello/issues">i</a><a href="#install">t</a><a id="user-content-install" href="#install"></a><h2 id="evil">x</h2><picture><source media="(prefers-color-scheme: dark)" srcset="dark.png 2x, https://e.com/a.png"><img src="light.png"></picture>"##,
            REPO,
            "",
        );
        assert!(
            html.contains(r#"href="https://github.com/octocat/hello/blob/HEAD/CONTRIBUTING.md""#),
            "{html}"
        );
        assert!(
            html.contains(r#"href="https://github.com/octocat/hello/issues""#),
            "{html}"
        );
        assert!(html.contains(r##"href="#user-content-install""##), "{html}");
        assert!(html.contains(r#"id="user-content-install""#), "{html}");
        assert!(!html.contains(r#"id="evil""#), "{html}");
        assert!(
            html.contains(
                "https://github.com/octocat/hello/raw/HEAD/dark.png 2x, https://e.com/a.png"
            ),
            "{html}"
        );
        assert!(
            html.contains(r#"rel="nofollow ugc noopener noreferrer""#),
            "{html}"
        );
    }
}
