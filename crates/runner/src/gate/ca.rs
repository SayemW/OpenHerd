//! The gate's certificate authority. The box trusts its certificate, so the gate reads the box's
//! HTTPS: each host gets a certificate of its own, signed by it. Made on first start
//! (`ca/gate-ca.pem`, and its key `ca/gate-ca-key.pem`, readable by its owner only) and used
//! after, while it's good.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, PublicKeyData as _, SerialNumber,
};
use rustls::ServerConfig;
use rustls::client::danger::ServerCertVerifier as _;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use time::{Duration, OffsetDateTime};

/// The CA's certificate, which the box trusts.
pub(crate) const CERT_FILE: &str = "gate-ca.pem";
/// The CA's key.
pub(crate) const KEY_FILE: &str = "gate-ca-key.pem";

/// The gate's certificate authority, and the hosts' certificates it made.
pub(crate) struct Ca {
    issuer: Issuer<'static, KeyPair>,
    cert: CertificateDer<'static>,
    leaf_key: KeyPair,
    signer: Arc<dyn rustls::sign::SigningKey>,
    provider: Arc<CryptoProvider>,
    made: Mutex<HashMap<String, Arc<CertifiedKey>>>,
}

/// The TLS the gate speaks: aws-lc-rs, given everywhere a config is built.
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// A random serial number.
fn serial() -> SerialNumber {
    let mut bytes = *uuid::Uuid::new_v4().as_bytes();
    bytes[0] &= 0x7f;
    SerialNumber::from_slice(&bytes)
}

impl Ca {
    /// The CA in `dir`: the one there, if it's good, else a new one written there.
    pub(crate) fn load_or_make(dir: &Path) -> anyhow::Result<Self> {
        if let Some(ca) = Self::load(dir) {
            return Ok(ca);
        }
        std::fs::create_dir_all(dir)?;
        let key = KeyPair::generate()?;
        let params = Self::params();
        let cert = params.self_signed(&key)?;
        write_atomic(&dir.join(KEY_FILE), key.serialize_pem().as_bytes(), true)?;
        write_atomic(&dir.join(CERT_FILE), cert.pem().as_bytes(), false)?;
        Self::new(Issuer::new(params, key), cert.der().clone())
    }

    /// The CA's own certificate's parameters.
    fn params() -> CertificateParams {
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "OpenHerd gate");
        name.push(DnType::OrganizationName, "OpenHerd");
        params.distinguished_name = name;
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(2);
        params.not_after = now + Duration::days(3650);
        params.serial_number = Some(serial());
        params
    }

    /// The CA in `dir`, if both files are there and still sign certificates the box accepts.
    fn load(dir: &Path) -> Option<Self> {
        let cert_pem = std::fs::read_to_string(dir.join(CERT_FILE)).ok()?;
        let key = KeyPair::from_pem(&std::fs::read_to_string(dir.join(KEY_FILE)).ok()?).ok()?;
        let der = CertificateDer::from(pem_der(&cert_pem)?);
        let spki = key.subject_public_key_info();
        if !der.windows(spki.len()).any(|w| w == spki.as_slice()) {
            return None; // a key that isn't the certificate's
        }
        let ca = Self::new(Issuer::from_ca_cert_pem(&cert_pem, key).ok()?, der).ok()?;
        ca.works().then_some(ca)
    }

    fn new(
        issuer: Issuer<'static, KeyPair>,
        cert: CertificateDer<'static>,
    ) -> anyhow::Result<Self> {
        let provider = provider();
        let leaf_key = KeyPair::generate()?;
        let der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));
        let signer = provider.key_provider.load_private_key(der)?;
        Ok(Self {
            issuer,
            cert,
            leaf_key,
            signer,
            provider,
            made: Mutex::new(HashMap::new()),
        })
    }

    /// Whether a certificate it makes now checks out against it (signature and dates).
    fn works(&self) -> bool {
        let mut roots = rustls::RootCertStore::empty();
        let Ok(()) = roots.add(self.cert.clone()) else {
            return false;
        };
        let Ok(verifier) = rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            self.provider.clone(),
        )
        .build() else {
            return false;
        };
        let Ok(leaf) = self.certified("check.openherd.invalid") else {
            return false;
        };
        let Ok(name) = ServerName::try_from("check.openherd.invalid") else {
            return false;
        };
        verifier
            .verify_server_cert(&leaf.cert[0], &[], &name, &[], UnixTime::now())
            .is_ok()
    }

    /// The CA's certificate (the tests trust it).
    #[cfg(test)]
    pub(crate) fn cert(&self) -> &CertificateDer<'static> {
        &self.cert
    }

    /// A certificate for `host` (a name or an address), signed by the CA.
    pub(crate) fn certified(&self, host: &str) -> Result<Arc<CertifiedKey>, String> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = made.get(host) {
            return Ok(found.clone());
        }
        let mut params =
            CertificateParams::new(vec![host.to_string()]).map_err(|e| e.to_string())?;
        if host.len() <= 64 {
            params.distinguished_name = DistinguishedName::new();
            params.distinguished_name.push(DnType::CommonName, host);
        }
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(2);
        params.not_after = now + Duration::days(365);
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.use_authority_key_identifier_extension = true;
        params.serial_number = Some(serial());
        let cert = params
            .signed_by(&self.leaf_key, &self.issuer)
            .map_err(|e| e.to_string())?;
        let certified = Arc::new(CertifiedKey::new(
            vec![cert.der().clone()],
            self.signer.clone(),
        ));
        if made.len() > 1000 {
            made.clear();
        }
        made.insert(host.to_string(), certified.clone());
        Ok(certified)
    }

    /// The TLS the gate speaks to the box for `host`, offering these protocols (ALPN).
    pub(crate) fn server_config(
        &self,
        host: &str,
        alpn: Vec<Vec<u8>>,
    ) -> Result<Arc<ServerConfig>, String> {
        let certified = self.certified(host)?;
        let mut config = ServerConfig::builder_with_provider(self.provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(One(certified)));
        config.alpn_protocols = alpn;
        Ok(Arc::new(config))
    }
}

/// The one certificate a connection to the box is made with.
#[derive(Debug)]
struct One(Arc<CertifiedKey>);

impl ResolvesServerCert for One {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.clone())
    }
}

/// The DER of the first certificate in a PEM text.
fn pem_der(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem
        .lines()
        .skip_while(|l| !l.starts_with("-----BEGIN CERTIFICATE-----"))
        .skip(1)
        .take_while(|l| !l.starts_with("-----END"))
        .collect();
    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, body.trim()).ok()
}

/// Writes `file` whole or not at all (a reader never sees half of it); `private`: readable by its
/// owner only.
fn write_atomic(file: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    let part = file.with_extension("part");
    let _ = std::fs::remove_file(&part);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut out = options.open(&part)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    std::fs::rename(&part, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_once_then_used_again() {
        let dir = std::env::temp_dir().join(format!("gate-ca-{}", uuid::Uuid::new_v4()));
        let first = Ca::load_or_make(&dir).unwrap();
        let pem = std::fs::read_to_string(dir.join(CERT_FILE)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.join(KEY_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "the key is its owner's only");
        }
        let again = Ca::load_or_make(&dir).unwrap();
        assert_eq!(first.cert(), again.cert());
        assert_eq!(std::fs::read_to_string(dir.join(CERT_FILE)).unwrap(), pem);
        assert!(again.works() && again.certified("::1").is_ok());
        // A key that isn't the certificate's: a new CA is made.
        std::fs::write(
            dir.join(KEY_FILE),
            KeyPair::generate().unwrap().serialize_pem(),
        )
        .unwrap();
        let fresh = Ca::load_or_make(&dir).unwrap();
        assert_ne!(fresh.cert(), first.cert());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
