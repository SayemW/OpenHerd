//! How often one address may start a project, however it starts one. Kept in memory, per
//! process.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::http::HeaderMap;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

/// New projects per hour from one address.
const PROJECTS_PER_HOUR: u32 = 20;
/// How many checks between forgetting the addresses that are back to a
/// full allowance, so the counts don't grow without end.
const PRUNE_EVERY: u32 = 1_024;

/// Counts new projects per address. The server makes one and shares it between the site's
/// form (`POST /new`), the API (`POST /v1/networks`) and the MCP tool `create_project`, so
/// no way in gives an address more than `PROJECTS_PER_HOUR` an hour. Clones share the count.
#[derive(Clone)]
pub struct NewProjects(Arc<DefaultKeyedRateLimiter<String>>, Arc<AtomicU32>);

impl std::fmt::Debug for NewProjects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NewProjects")
    }
}

impl Default for NewProjects {
    fn default() -> Self {
        let per_hour = NonZeroU32::new(PROJECTS_PER_HOUR).unwrap_or(NonZeroU32::MIN);
        Self(
            Arc::new(RateLimiter::keyed(Quota::per_hour(per_hour))),
            Arc::new(AtomicU32::new(0)),
        )
    }
}

impl NewProjects {
    /// Counts a new project from the request's address. False if that
    /// address has started too many this hour.
    #[must_use]
    pub fn allow(&self, headers: &HeaderMap, peer: SocketAddr) -> bool {
        if self
            .1
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(PRUNE_EVERY)
        {
            self.0.retain_recent();
            self.0.shrink_to_fit();
        }
        self.0.check_key(&client_address(headers, peer)).is_ok()
    }
}

/// Where a request came from, as every limit per address counts it: `X-Real-IP`, which the
/// proxy in front of us sets to the visitor's address (Railway's edge replaces any copy a
/// visitor sends, and takes it from Cloudflare when Cloudflare is in front), else the first
/// `X-Forwarded-For` address, else the peer's.
///
/// An IPv6 address counts as its /64, the block one home or server is usually given: one
/// machine may have any of its 2^64 addresses, and each would otherwise get a full allowance.
#[must_use]
pub fn client_address(headers: &HeaderMap, peer: SocketAddr) -> String {
    let sent = header(headers, "x-real-ip")
        .or_else(|| header(headers, "x-forwarded-for").and_then(|v| v.split(',').next()))
        .map(str::trim)
        .filter(|v| !v.is_empty());
    match sent {
        Some(sent) => sent.parse().map_or_else(|_| sent.to_owned(), counted_as),
        None => counted_as(peer.ip()),
    }
}

/// What `ip` counts as: an IPv4 address as it is (also when written as IPv6), an IPv6 address
/// as its /64.
fn counted_as(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => {
            let block = Ipv6Addr::from(u128::from(v6) & (u128::MAX << 64));
            format!("{block}/64")
        }
    }
}

/// A header's value, if it's text.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn the_proxy_address_comes_first() {
        let peer: SocketAddr = "10.0.0.1:9".parse().unwrap();
        let both = headers(&[
            ("x-real-ip", "198.51.100.4"),
            ("x-forwarded-for", "203.0.113.7, 198.51.100.4"),
        ]);
        assert_eq!(client_address(&both, peer), "198.51.100.4");
        let forwarded = headers(&[("x-forwarded-for", " 203.0.113.7 , 10.0.0.2")]);
        assert_eq!(client_address(&forwarded, peer), "203.0.113.7");
        assert_eq!(
            client_address(&headers(&[("x-real-ip", " ")]), peer),
            "10.0.0.1"
        );
        assert_eq!(client_address(&HeaderMap::new(), peer), "10.0.0.1");
    }

    #[test]
    fn an_ipv6_address_counts_as_its_64() {
        let peer: SocketAddr = "[2001:db8:1:2:3:4:5:6]:9".parse().unwrap();
        assert_eq!(client_address(&HeaderMap::new(), peer), "2001:db8:1:2::/64");
        let sent = headers(&[("x-real-ip", "2001:db8:1:2:ffff::1")]);
        assert_eq!(client_address(&sent, peer), "2001:db8:1:2::/64");
        let other = headers(&[("x-real-ip", "2001:db8:1:3::1")]);
        assert_eq!(client_address(&other, peer), "2001:db8:1:3::/64");
        // IPv4 written as IPv6 is IPv4.
        let mapped = headers(&[("x-real-ip", "::ffff:198.51.100.4")]);
        assert_eq!(client_address(&mapped, peer), "198.51.100.4");
    }
}
