//! Resolving webhook hosts as the system does, but refusing a name if any
//! of its addresses is one a webhook may not reach (see
//! [`openherd_core::webhook::address`]). The check happens as the
//! connection is made, so DNS that changed since the webhook was set can't
//! point it at the server's own network.

use std::error::Error as StdError;
use std::fmt;
use std::net::SocketAddr;

use openherd_core::webhook::address;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// The resolver for webhook POSTs.
pub(super) struct PublicOnly {
    /// Let `localhost` resolve to loopback: the server's test setting.
    pub(super) local: bool,
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let local = self.local;
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if found.is_empty() {
                return Err(std::io::Error::other("the host has no address").into());
            }
            if !found.iter().all(|a| address::allowed(&host, a.ip(), local)) {
                return Err(Box::new(Refused) as Box<dyn StdError + Send + Sync>);
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// A host resolved to an address webhooks may not reach.
#[derive(Debug)]
struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the host resolves to an address webhooks may not reach")
    }
}

impl StdError for Refused {}

/// Whether `error` came from refusing a host's address.
pub(super) fn refused(error: &reqwest::Error) -> bool {
    let mut source = error.source();
    while let Some(cause) = source {
        if cause.is::<Refused>() {
            return true;
        }
        source = cause.source();
    }
    false
}
