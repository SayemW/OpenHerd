//! Where a webhook may point: an `https://` URL with no user or password,
//! on a public host. A host that is, or resolves to, a loopback, private,
//! link-local, carrier-grade NAT or cloud metadata address
//! (169.254.169.254) is refused, so a webhook can't reach the server's own
//! network. The server checks again when it connects (its resolver uses
//! [`allowed`]), so DNS that changes after the check doesn't get past it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use url::{Host, Url};

use crate::{Error, Result};

/// The longest URL, in bytes.
pub const MAX_URL: usize = 2_000;

/// How long resolving a host may take when a webhook is set.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);

/// IPv4 blocks that aren't the public internet.
const BLOCKED_V4: [(Ipv4Addr, u8); 14] = [
    (Ipv4Addr::UNSPECIFIED, 8),           // "this network"
    (Ipv4Addr::new(10, 0, 0, 0), 8),      // private
    (Ipv4Addr::new(100, 64, 0, 0), 10),   // carrier-grade NAT
    (Ipv4Addr::new(127, 0, 0, 0), 8),     // loopback
    (Ipv4Addr::new(169, 254, 0, 0), 16),  // link-local, cloud metadata
    (Ipv4Addr::new(172, 16, 0, 0), 12),   // private
    (Ipv4Addr::new(192, 0, 0, 0), 24),    // protocol assignments
    (Ipv4Addr::new(192, 0, 2, 0), 24),    // documentation
    (Ipv4Addr::new(192, 88, 99, 0), 24),  // 6to4 relays
    (Ipv4Addr::new(192, 168, 0, 0), 16),  // private
    (Ipv4Addr::new(198, 18, 0, 0), 15),   // benchmarking
    (Ipv4Addr::new(198, 51, 100, 0), 24), // documentation
    (Ipv4Addr::new(203, 0, 113, 0), 24),  // documentation
    (Ipv4Addr::new(224, 0, 0, 0), 3),     // multicast, reserved, broadcast
];

/// IPv6 blocks that aren't the public internet. Blocks that carry an IPv4
/// address are judged by it instead (see [`embedded_v4`]).
const BLOCKED_V6: [(Ipv6Addr, u8); 9] = [
    (Ipv6Addr::UNSPECIFIED, 96), // unspecified, loopback, IPv4-compatible
    (Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48), // local NAT64
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64), // discard
    (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32), // Teredo
    (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32), // documentation
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7), // unique local, AWS metadata
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10), // link-local
    (Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10), // site-local
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8), // multicast
];

/// Whether `ip` is on the public internet.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => embedded_v4(v6).map_or_else(|| public_v6(v6), public_v4),
    }
}

/// Whether a webhook on `host` may connect to `ip`: a public address, or
/// with `local` (a test server's setting) loopback for `localhost` and
/// `127.0.0.1`.
#[must_use]
pub fn allowed(host: &str, ip: IpAddr, local: bool) -> bool {
    is_public(ip) || (local && is_local_host(host) && ip.is_loopback())
}

/// The URL in `raw`, if a webhook may use it. With `local`, `http://` and
/// `https://` on `localhost` and `127.0.0.1` pass too: for tests. Doesn't
/// resolve host names; [`check_resolved`] does.
///
/// # Errors
/// [`Error::Invalid`] saying what to change.
pub fn checked_url(raw: &str, local: bool) -> Result<Url> {
    let raw = raw.trim();
    if raw.len() > MAX_URL {
        return Err(invalid(&format!(
            "The URL is too long: at most {MAX_URL} characters."
        )));
    }
    let url = Url::parse(raw).map_err(|_| {
        invalid("`url` isn't a URL. Give the full address, like https://example.com/hook.")
    })?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid(
            "The URL can't hold a user name or password. Send the key in `authorization` instead.",
        ));
    }
    let local = local && url.host_str().is_some_and(is_local_host);
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        _ => return Err(invalid("Use an https:// URL.")),
    }
    let ip = match url.host() {
        Some(Host::Ipv4(ip)) => IpAddr::V4(ip),
        Some(Host::Ipv6(ip)) => IpAddr::V6(ip),
        Some(Host::Domain(_)) => return Ok(url),
        None => {
            return Err(invalid(
                "The URL has no host. Give one, like https://example.com/hook.",
            ));
        }
    };
    if allowed(url.host_str().unwrap_or_default(), ip, local) {
        Ok(url)
    } else {
        Err(private())
    }
}

/// Checks that `url`'s host name resolves, only to addresses a webhook may
/// reach (see [`allowed`]). An address in the URL itself passes: check it
/// with [`checked_url`].
///
/// # Errors
/// [`Error::Invalid`] if the name doesn't resolve, or resolves to an
/// address that isn't public.
pub async fn check_resolved(url: &Url, local: bool) -> Result<()> {
    let Some(Host::Domain(name)) = url.host() else {
        return Ok(());
    };
    let port = url.port_or_known_default().unwrap_or(443);
    let found = tokio::time::timeout(RESOLVE_TIMEOUT, tokio::net::lookup_host((name, port))).await;
    let Ok(Ok(addresses)) = found else {
        return Err(invalid(&format!(
            "`{name}` doesn't resolve. Check the host name in the URL."
        )));
    };
    let ips: Vec<IpAddr> = addresses.map(|a| a.ip()).collect();
    if ips.is_empty() {
        return Err(invalid(&format!(
            "`{name}` has no address. Check the host name."
        )));
    }
    if ips.iter().all(|&ip| allowed(name, ip, local)) {
        Ok(())
    } else {
        Err(private())
    }
}

fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1")
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let bits = u32::from(ip);
    !BLOCKED_V4.iter().any(|&(net, len)| {
        let shift = 32 - u32::from(len);
        (bits ^ u32::from(net)).checked_shr(shift).unwrap_or(0) == 0
    })
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let bits = u128::from(ip);
    !BLOCKED_V6.iter().any(|&(net, len)| {
        let shift = 128 - u32::from(len);
        (bits ^ u128::from(net)).checked_shr(shift).unwrap_or(0) == 0
    })
}

/// The IPv4 address inside `ip`, for the blocks that carry one: mapped
/// (`::ffff:a.b.c.d`), NAT64 (`64:ff9b::a.b.c.d`) and 6to4 (`2002:aabb:ccdd::`).
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return Some(v4);
    }
    let ([0x64, 0xff9b, 0, 0, 0, 0, hi, lo] | [0x2002, hi, lo, ..]) = ip.segments() else {
        return None;
    };
    let [first, second] = hi.to_be_bytes();
    let [third, fourth] = lo.to_be_bytes();
    Some(Ipv4Addr::new(first, second, third, fourth))
}

fn private() -> Error {
    invalid(
        "The URL's host is, or resolves to, a private, loopback or link-local address. \
         Give a public https:// URL.",
    )
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn only_public_addresses_are_public() {
        for public in [
            "1.1.1.1",
            "8.8.8.8",
            "100.128.0.1",
            "2606:4700::1111",
            "2002:101:101::",
        ] {
            assert!(is_public(ip(public)), "{public}");
        }
        for private in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a9fe:a9fe",
            "2002:a9fe:a9fe::",
            "fd00:ec2::254",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip(private)), "{private}");
        }
    }

    #[test]
    fn urls_must_be_https_public_and_without_credentials() {
        assert!(checked_url("https://example.com/hook?key=1", false).is_ok());
        assert!(checked_url("https://1.1.1.1/hook", false).is_ok());
        for bad in [
            "http://example.com/hook",
            "ftp://example.com/hook",
            "https://user:pass@example.com/hook",
            "https://user@example.com/hook",
            "https://10.0.0.1/hook",
            "https://169.254.169.254/latest/meta-data",
            "https://0x7f000001/hook",
            "https://[::1]/hook",
            "https://[::ffff:192.168.0.1]/hook",
            "http://127.0.0.1:9/hook",
            "not a url",
        ] {
            assert!(checked_url(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn tests_may_use_localhost() {
        assert!(checked_url("http://127.0.0.1:9/hook", true).is_ok());
        assert!(checked_url("http://localhost:9/hook", true).is_ok());
        assert!(checked_url("http://127.0.0.2:9/hook", true).is_err());
        assert!(checked_url("http://example.com/hook", true).is_err());
        assert!(allowed("localhost", ip("::1"), true));
        assert!(!allowed("localhost", ip("::1"), false));
        assert!(!allowed("evil.example", ip("127.0.0.1"), true));
    }
}
