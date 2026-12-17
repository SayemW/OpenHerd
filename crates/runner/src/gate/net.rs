//! This computer and its network stay out: which addresses are on the internet, and connections
//! made only to an address the gate checked, looked up fresh, so a name can't turn local between
//! the check and the connection (DNS rebinding).

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::net::TcpStream;

/// Why the gate refused a connection.
pub(crate) const LOCAL: &str =
    "the gate keeps this computer and its network out (only the internet is open)";

/// Whether an address is on the internet: not this computer, a private or shared network,
/// link-local, multicast, reserved, documentation, an IPv4 address dressed as IPv6, or the like.
pub(crate) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

/// IPv4 blocks off the internet (IANA's special-purpose registry, and multicast).
const NOT_PUBLIC_V4: [([u8; 4], u8); 15] = [
    ([0, 0, 0, 0], 8),       // this network, unspecified
    ([10, 0, 0, 0], 8),      // private
    ([100, 64, 0, 0], 10),   // shared (CGNAT)
    ([127, 0, 0, 0], 8),     // loopback
    ([169, 254, 0, 0], 16),  // link-local, cloud metadata
    ([172, 16, 0, 0], 12),   // private
    ([192, 0, 0, 0], 24),    // IETF protocol assignments
    ([192, 0, 2, 0], 24),    // documentation
    ([192, 88, 99, 0], 24),  // 6to4 relays
    ([192, 168, 0, 0], 16),  // private
    ([198, 18, 0, 0], 15),   // benchmarking
    ([198, 51, 100, 0], 24), // documentation
    ([203, 0, 113, 0], 24),  // documentation
    ([224, 0, 0, 0], 4),     // multicast
    ([240, 0, 0, 0], 4),     // reserved, broadcast
];

fn public_v4(ip: Ipv4Addr) -> bool {
    let n = u32::from(ip);
    !NOT_PUBLIC_V4.iter().any(|&(net, len)| {
        let mask = u32::MAX.checked_shl(32 - u32::from(len)).unwrap_or(0);
        n & mask == u32::from(Ipv4Addr::from(net)) & mask
    })
}

/// IPv6 blocks off the internet inside global unicast (`2000::/3`), the only IPv6 let out.
const NOT_PUBLIC_V6: [(u128, u8); 5] = [
    (0x2001_0000 << 96, 23), // IETF protocol assignments, Teredo
    (0x2001_0db8 << 96, 32), // documentation
    (0x2002 << 112, 16),     // 6to4, an IPv4 address inside
    (0x3ffe << 112, 16),     // the old 6bone
    (0x3fff << 112, 20),     // documentation
];

fn public_v6(ip: Ipv6Addr) -> bool {
    let n = u128::from(ip);
    if n >> 96 == 0x0064_ff9b {
        // The NAT64 prefix (`64:ff9b::/96`) carries an IPv4 address: that one is checked.
        let middle = (n >> 32) & u128::from(u64::MAX);
        let v4 = u32::try_from(n & u128::from(u32::MAX)).unwrap_or(0);
        return middle == 0 && public_v4(Ipv4Addr::from(v4));
    }
    let global_unicast = n >> 125 == 1;
    global_unicast
        && !NOT_PUBLIC_V6.iter().any(|&(net, len)| {
            let mask = u128::MAX.checked_shl(128 - u32::from(len)).unwrap_or(0);
            n & mask == net & mask
        })
}

/// A host as the gate compares it: lowercased, without brackets or trailing dots.
pub(crate) fn bare(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_lowercase()
        .trim_end_matches('.')
        .to_string()
}

/// Whether a name is local by its shape: one word (the box, a router) or a local domain.
pub(crate) fn local_name(host: &str) -> bool {
    const LOCAL_DOMAINS: [&str; 6] = [
        "localhost",
        "local",
        "internal",
        "lan",
        "localdomain",
        "home.arpa",
    ];
    let host = bare(host);
    if !host.contains('.') && !host.contains(':') {
        return true;
    }
    LOCAL_DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Looks names up.
pub(crate) trait Resolve: Send + Sync {
    /// The addresses `host` has now.
    fn lookup(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>>;
}

/// The system's resolver.
pub(crate) struct System;

impl Resolve for System {
    fn lookup(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>> {
        Ok((host, port).to_socket_addrs()?.map(|a| a.ip()).collect())
    }
}

/// Why a connection wasn't made.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// The host is this computer or its network.
    Local,
    /// It couldn't be reached (or looked up): what went wrong.
    Failed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local => f.write_str(LOCAL),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The gate's view of the network: a resolver, and the names it found local or not lately.
pub(crate) struct Net {
    resolver: Box<dyn Resolve>,
    seen: Mutex<HashMap<String, (bool, f64)>>,
    /// Tests only: their upstreams are on this computer.
    #[cfg(test)]
    pub(crate) let_loopback: bool,
}

impl Net {
    /// The network, looked up with `resolver`.
    pub(crate) fn new(resolver: Box<dyn Resolve>) -> Self {
        Self {
            resolver,
            seen: Mutex::new(HashMap::new()),
            #[cfg(test)]
            let_loopback: false,
        }
    }

    /// Whether the gate may connect to this address.
    pub(crate) fn allows(&self, ip: IpAddr) -> bool {
        public(ip) || self.test_loopback(ip)
    }

    #[cfg(test)]
    fn test_loopback(&self, ip: IpAddr) -> bool {
        self.let_loopback && ip.is_loopback()
    }

    #[cfg(not(test))]
    #[allow(clippy::unused_self)] // the tests' version reads `self`
    fn test_loopback(&self, _ip: IpAddr) -> bool {
        false
    }

    /// The addresses `host` has now, an address as itself.
    fn addresses(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>> {
        match host.parse::<IpAddr>() {
            Ok(ip) => Ok(vec![ip]),
            Err(_) => self.resolver.lookup(host, port),
        }
    }

    /// Whether a host is this computer, its network, or anything else not on the internet. A
    /// name's answer is kept a minute; one that can't be looked up isn't local (its connection
    /// fails anyway). Blocks: a lookup.
    pub(crate) fn local(&self, host: &str) -> bool {
        let host = bare(host);
        if local_name(&host) {
            return true;
        }
        let now = crate::paths::now();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&(found, when)) = seen.get(&host)
            && when > now - 60.0
        {
            return found;
        }
        drop(seen);
        let found = self
            .addresses(&host, 0)
            .is_ok_and(|ips| ips.iter().any(|ip| !self.allows(*ip)));
        seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() > 10_000 {
            seen.clear();
        }
        seen.insert(host, (found, now));
        found
    }

    /// Where to connect for `host`: its addresses, looked up fresh, every one on the internet.
    /// Blocks: a lookup.
    pub(crate) fn checked(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, Refusal> {
        let host = bare(host);
        let found = self
            .addresses(&host, port)
            .map_err(|e| Refusal::Failed(format!("{host} couldn't be looked up: {e}")))?;
        if self.local(&host) || found.is_empty() || found.iter().any(|ip| !self.allows(*ip)) {
            return Err(Refusal::Local);
        }
        Ok(found
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect())
    }

    /// A connection to `host`, made to an address the gate checked.
    pub(crate) async fn connect(
        self: &Arc<Self>,
        host: &str,
        port: u16,
    ) -> Result<TcpStream, Refusal> {
        let net = self.clone();
        let name = host.to_string();
        let addrs = tokio::task::spawn_blocking(move || net.checked(&name, port))
            .await
            .map_err(|e| Refusal::Failed(e.to_string()))??;
        let mut last = format!("{host} couldn't be reached");
        for addr in addrs {
            match tokio::time::timeout(Duration::from_secs(15), TcpStream::connect(addr)).await {
                Ok(Ok(stream)) => {
                    let _ = stream.set_nodelay(true);
                    return Ok(stream);
                }
                Ok(Err(e)) => last = format!("{host} couldn't be reached: {e}"),
                Err(_) => last = format!("{host} didn't answer in time"),
            }
        }
        Err(Refusal::Failed(last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn only_the_internet_is_public() {
        for local in [
            "127.0.0.1",
            "127.255.0.9",
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "172.16.5.4",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.254",
            "224.0.0.1",
            "239.255.255.250",
            "240.0.0.1",
            "255.255.255.255",
            "192.0.0.9",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.7",
            "203.0.113.9",
            "192.88.99.1",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:8.8.8.8",
            "::127.0.0.1",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "fec0::1",
            "2001:db8::1",
            "2001::1",
            "2002:7f00:1::1",
            "64:ff9b::a00:1",
            "64:ff9b:1::1",
            "100::1",
            "3fff::1",
            "5f00::1",
        ] {
            assert!(!public(ip(local)), "{local} must not be public");
        }
        for open in [
            "8.8.8.8",
            "1.1.1.1",
            "93.184.216.34",
            "172.32.0.1",
            "100.128.0.1",
            "192.0.3.1",
            "2606:4700::1111",
            "2a00:1450:4001::1",
            "2001:4860:4860::8888",
            "64:ff9b::808:808",
        ] {
            assert!(public(ip(open)), "{open} is on the internet");
        }
    }

    #[test]
    fn one_word_names_and_local_domains_are_local() {
        for name in [
            "localhost",
            "openherd-box",
            "router.lan",
            "host.docker.internal",
            "x.local",
            "Printer.Home.Arpa.",
            "a.localdomain",
            "LOCALHOST.",
        ] {
            assert!(local_name(&bare(name)), "{name}");
        }
        for name in ["example.com", "lan.example.com", "localhost.example", "::1"] {
            assert!(!local_name(name), "{name}");
        }
    }

    struct Fixed(Vec<IpAddr>);

    impl Resolve for Fixed {
        fn lookup(&self, _host: &str, _port: u16) -> io::Result<Vec<IpAddr>> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn every_address_a_name_has_must_be_public() {
        let net = Net::new(Box::new(Fixed(vec![ip("93.184.216.34"), ip("10.0.0.1")])));
        assert!(net.local("mixed.example"));
        assert!(matches!(
            net.checked("mixed.example", 443),
            Err(Refusal::Local)
        ));
        let net = Net::new(Box::new(Fixed(vec![ip("93.184.216.34")])));
        assert!(!net.local("example.com"));
        let to = net.checked("example.com", 443).unwrap();
        assert_eq!(to, vec!["93.184.216.34:443".parse().unwrap()]);
        assert!(matches!(net.checked("127.0.0.1", 80), Err(Refusal::Local)));
        assert!(matches!(net.checked("localhost", 80), Err(Refusal::Local)));
    }
}
