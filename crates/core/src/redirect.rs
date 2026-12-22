//! Where an app may have us take a person back to, once they press Connect (OAuth's redirect URI).

use url::{Host, Url};

/// The longest address an app may give.
const MAX_LEN: usize = 2_000;

/// Whether an app may register `uri`: an `https` address, or plain `http` to the person's own
/// computer, where apps listen while the person signs in.
#[must_use]
pub fn allowed(uri: &str) -> bool {
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    let secure = url.scheme() == "https" && url.host().is_some();
    uri.len() <= MAX_LEN
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && (secure || local(&url))
}

/// Whether `asked` is `registered`. They must be the same, except that an address on the
/// person's own computer may have any port (RFC 8252, section 7.3): apps listen on a free one.
#[must_use]
pub fn matches(registered: &str, asked: &str) -> bool {
    if registered == asked {
        return true;
    }
    let (Ok(registered), Ok(mut asked)) = (Url::parse(registered), Url::parse(asked)) else {
        return false;
    };
    local(&asked) && asked.set_port(registered.port()).is_ok() && asked == registered
}

/// The host `uri` takes a person to, for the page to show; `None` for their own computer.
#[must_use]
pub fn site(uri: &str) -> Option<String> {
    let url = Url::parse(uri).ok().filter(|url| !local(url))?;
    url.host_str().map(str::to_owned)
}

/// Whether `url` is plain `http` to this computer. Parsed, not matched as text, so
/// `http://localhost:@evil.example/` is the host it names.
fn local(url: &Url) -> bool {
    let here = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    url.scheme() == "http" && here
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_and_this_computer_are_allowed_and_nothing_else() {
        for good in [
            "https://claude.ai/api/mcp/auth_callback",
            "http://localhost:3118/callback",
            "http://127.0.0.1:1/cb",
            "http://[::1]:9/cb",
        ] {
            assert!(allowed(good), "{good}");
        }
        for bad in [
            "http://evil.example/cb",
            "http://localhost:@evil.example/",
            "https://user:pw@app.example/cb",
            "https://app.example/cb#x",
            "javascript:alert(1)",
            "cursor://anysphere/cb",
            "not an address",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
        assert!(!allowed(&format!(
            "https://a.example/{}",
            "x".repeat(MAX_LEN)
        )));
    }

    #[test]
    fn only_this_computers_port_may_differ() {
        let here = "http://localhost/callback";
        assert!(matches(here, here));
        assert!(matches(here, "http://localhost:54321/callback"));
        assert!(matches("http://127.0.0.1:7/cb", "http://127.0.0.1:8/cb"));
        assert!(!matches(here, "http://localhost:54321/other"));
        assert!(!matches(here, "http://127.0.0.1:54321/callback"));
        assert!(!matches(here, "http://localhost:1/callback?x=1"));
        let site = "https://app.example/cb";
        assert!(matches(site, site));
        assert!(!matches(site, "https://app.example:8443/cb"));
        assert!(!matches(site, "https://evil.example/cb"));
    }

    #[test]
    fn a_site_is_named_and_this_computer_isnt() {
        assert_eq!(site("https://claude.ai/x").as_deref(), Some("claude.ai"));
        assert_eq!(site("http://localhost:1/x"), None);
    }
}
