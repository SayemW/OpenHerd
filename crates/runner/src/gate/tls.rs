//! The TLS the gate speaks to the internet: every service's certificate checked against the
//! web's roots (Mozilla's, from `webpki-roots`), for the name the box asked for.

use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use super::ca::provider;

/// Which protocols the gate offers a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Alpn {
    /// HTTP/2 or HTTP/1.1, the service's choice.
    Http,
    /// HTTP/1.1 only (WebSocket upgrades, the gate's own requests).
    H1,
    /// None (TCP that isn't HTTP).
    None,
}

/// The gate's TLS to services.
pub(crate) struct Tls {
    http: Arc<ClientConfig>,
    h1: Arc<ClientConfig>,
    none: Arc<ClientConfig>,
}

impl Tls {
    /// TLS that trusts `roots`.
    pub(crate) fn new(roots: &Arc<RootCertStore>) -> anyhow::Result<Self> {
        let make = |alpn: &[&[u8]]| -> anyhow::Result<Arc<ClientConfig>> {
            let mut config = ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()?
                .with_root_certificates(roots.clone())
                .with_no_client_auth();
            config.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
            Ok(Arc::new(config))
        };
        Ok(Self {
            http: make(&[b"h2", b"http/1.1"])?,
            h1: make(&[b"http/1.1"])?,
            none: make(&[])?,
        })
    }

    /// The web's roots.
    pub(crate) fn web_roots() -> Arc<RootCertStore> {
        Arc::new(RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        })
    }

    /// TLS over `tcp` to `host`, its certificate checked for that name (or address).
    pub(crate) async fn connect(
        &self,
        alpn: Alpn,
        host: &str,
        tcp: TcpStream,
    ) -> Result<TlsStream<TcpStream>, String> {
        let config = match alpn {
            Alpn::Http => &self.http,
            Alpn::H1 => &self.h1,
            Alpn::None => &self.none,
        };
        let name = ServerName::try_from(host.to_string())
            .map_err(|_| format!("{host} isn't a name TLS can check"))?;
        let connecting = TlsConnector::from(config.clone()).connect(name, tcp);
        match tokio::time::timeout(std::time::Duration::from_secs(20), connecting).await {
            Ok(Ok(stream)) => Ok(stream),
            Ok(Err(e)) => Err(format!("TLS to {host} failed: {e}")),
            Err(_) => Err(format!("TLS to {host} didn't finish in time")),
        }
    }
}
