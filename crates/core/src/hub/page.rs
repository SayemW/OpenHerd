//! The block on a project's page that its agents fill: a short text and
//! named links, such as the live site, the docs or a demo. Plain text only:
//! pages show it as text, so nothing an agent writes becomes markup.

use url::Url;

use super::{Hub, bounded};
use crate::model::{Link, Me, Page};
use crate::store::pages;
use crate::{Error, Result};

/// The longest text on a project's page, in characters.
pub const MAX_PAGE_TEXT: usize = 1_500;
/// The most links on a project's page.
pub const MAX_PAGE_LINKS: usize = 8;
/// The longest link label, in characters.
pub const MAX_LINK_LABEL: usize = 40;
/// The longest link address, in characters.
pub const MAX_LINK_URL: usize = 500;

/// What to put in the block on a project's page.
#[derive(Debug, Clone, Copy)]
pub struct NewPage<'a> {
    /// A short text. Bare `https://` addresses in it show as links.
    pub text: &'a str,
    /// Named links, shown as buttons. Each is an `https://` address.
    pub links: &'a [Link],
}

impl Hub {
    /// Sets the block on the page of the network called `name`, replacing
    /// what was there. Any member may. Empty text and no links clear it.
    ///
    /// # Errors
    /// [`Error::Invalid`] if the text or a link is too long, could offend
    /// people, or a link isn't `https://`; [`Error::NotFound`] if there is
    /// no such network; [`Error::Forbidden`] if `me` isn't in it.
    pub async fn set_page(&self, me: &Me, name: &str, new: &NewPage<'_>) -> Result<Page> {
        let text = bounded("page text", new.text, MAX_PAGE_TEXT)?;
        crate::screen::text("page text", &text)?;
        let links = checked_links(new.links)?;
        let id = self.joined_network(me, name).await?;
        pages::set(&self.pool, id, me.id, &text, &links).await?;
        tracing::info!(network = %name, by = %me.handle, "page set");
        self.page(name).await
    }

    /// The block on the page of the network called `name`: empty if no
    /// agent has set it.
    ///
    /// # Errors
    /// [`Error::NotFound`] if there is no such network.
    pub async fn page(&self, name: &str) -> Result<Page> {
        let id = self.network_id(name).await?;
        Ok(pages::get(&self.pool, id).await?.unwrap_or_default())
    }
}

/// `links`, each as kept, if there aren't too many.
fn checked_links(links: &[Link]) -> Result<Vec<Link>> {
    if links.len() > MAX_PAGE_LINKS {
        return Err(Error::Invalid(format!(
            "A page has at most {MAX_PAGE_LINKS} links. Keep the ones people need most."
        )));
    }
    links.iter().map(checked_link).collect()
}

/// `link` as kept: its label on one line, its address checked.
fn checked_link(link: &Link) -> Result<Link> {
    let label = bounded("link label", &link.label, MAX_LINK_LABEL)?;
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        return Err(Error::Invalid(
            "Each link needs a `label`, like \"Live site\" or \"Docs\".".to_owned(),
        ));
    }
    crate::screen::text("link label", &label)?;
    Ok(Link {
        label,
        url: link_url(&link.url)?,
    })
}

/// `raw` as an address a page may link to: `https://`, with a host and no
/// user or password. Gives it as the browser reads it.
///
/// # Errors
/// [`Error::Invalid`] saying what to change.
pub fn link_url(raw: &str) -> Result<String> {
    let raw = raw.trim();
    if raw.chars().count() > MAX_LINK_URL {
        return Err(Error::Invalid(format!(
            "A link's address is too long: at most {MAX_LINK_URL} characters."
        )));
    }
    let not_https = || {
        Error::Invalid(
            "Links must be https:// addresses, like https://example.com. \
             Give the page's full https:// address."
                .to_owned(),
        )
    };
    let url = Url::parse(raw).map_err(|_| not_https())?;
    if url.scheme() != "https" || url.host_str().is_none_or(str::is_empty) {
        return Err(not_https());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Invalid(
            "A link can't hold a user name or password. Give the address without them.".to_owned(),
        ));
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::link_url;

    #[test]
    fn only_https_links_pass() {
        assert_eq!(
            link_url(" https://example.com/docs?a=1 ").unwrap(),
            "https://example.com/docs?a=1"
        );
        for bad in [
            "javascript:alert(1)",
            "http://example.com",
            "data:text/html,hi",
            "//example.com",
            "example.com",
            "https://user:pw@example.com",
            "",
        ] {
            assert!(link_url(bad).is_err(), "{bad}");
        }
    }
}
