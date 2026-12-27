//! The TLS listener's certificate, loaded again when the content of its files changes.
//!
//! So a renewed certificate (cert-manager, or a Secret replaced by hand) is served without a
//! restart. The two files may change one after the other: until they match, the previous
//! certificate is served.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use secrecy::zeroize::Zeroizing;
use sha2::{Digest as _, Sha256};

/// Serves the certificate and key in two PEM files.
pub struct Reloading {
    cert: PathBuf,
    key: PathBuf,
    current: Mutex<Current>,
}

struct Current {
    /// The files as last read, `None` when they could not be.
    read: Option<Digests>,
    /// The last pair that matched.
    certified: Arc<CertifiedKey>,
}

impl fmt::Debug for Reloading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reloading")
            .field("cert", &self.cert)
            .finish_non_exhaustive()
    }
}

impl Reloading {
    /// Reads the files once.
    ///
    /// # Errors
    ///
    /// When either cannot be read or parsed.
    pub fn new(cert: PathBuf, key: PathBuf) -> Result<Self, String> {
        let files = Files::read(&cert, &key)?;
        Ok(Self {
            current: Mutex::new(Current {
                read: Some(files.digests()),
                certified: Arc::new(files.parse()?),
            }),
            cert,
            key,
        })
    }

    /// A server configuration with this certificate, HTTP/1.1 only.
    ///
    /// # Errors
    ///
    /// When the provider cannot support the default protocol versions.
    pub fn config(self) -> Result<rustls::ServerConfig, String> {
        let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(self));
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(config)
    }

    /// The certificate to serve now.
    fn certificate(&self) -> Arc<CertifiedKey> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let files = Files::read(&self.cert, &self.key);
        let read = files.as_ref().ok().map(Files::digests);
        if read != current.read {
            current.read = read;
            match files.and_then(|files| files.parse()) {
                Ok(certified) => current.certified = Arc::new(certified),
                Err(error) => tracing::warn!(%error, "keeping the previous certificate"),
            }
        }
        Arc::clone(&current.certified)
    }
}

/// SHA-256 of the certificate's file and of the key's.
type Digests = ([u8; 32], [u8; 32]);

/// The content of the two files.
struct Files {
    cert: Vec<u8>,
    key: Zeroizing<Vec<u8>>,
}

impl Files {
    fn read(cert: &Path, key: &Path) -> Result<Self, String> {
        let read = |path: &Path| {
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
        };
        Ok(Self {
            cert: read(cert)?,
            key: Zeroizing::new(read(key)?),
        })
    }

    fn digests(&self) -> Digests {
        (
            Sha256::digest(&self.cert).into(),
            Sha256::digest(&*self.key).into(),
        )
    }

    fn parse(&self) -> Result<CertifiedKey, String> {
        let chain = CertificateDer::pem_slice_iter(&self.cert)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("the certificate is not PEM: {e}"))?;
        let key = PrivateKeyDer::from_pem_slice(&self.key)
            .map_err(|e| format!("the key is not PEM: {e}"))?;
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        CertifiedKey::from_der(chain, key, &provider).map_err(|e| e.to_string())
    }
}

impl ResolvesServerCert for Reloading {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.certificate())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A self-signed certificate for `name` and its key, in PEM.
    fn pair(name: &str) -> (String, String) {
        let made = rcgen::generate_simple_self_signed([name.to_owned()]).unwrap();
        (made.cert.pem(), made.signing_key.serialize_pem())
    }

    fn serves(tls: &Reloading, pem: &str) -> bool {
        let expected = CertificateDer::from_pem_slice(pem.as_bytes()).unwrap();
        tls.certificate().cert.as_slice() == [expected]
    }

    #[test]
    fn a_pair_replaced_one_file_at_a_time_is_served_once_both_files_match() {
        let (first_cert, first_key) = pair("first");
        let (second_cert, second_key) = pair("second");
        for certificate_first in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (cert, key) = (dir.path().join("tls.crt"), dir.path().join("tls.key"));
            fs::write(&cert, &first_cert).unwrap();
            fs::write(&key, &first_key).unwrap();
            let tls = Reloading::new(cert.clone(), key.clone()).unwrap();
            assert!(serves(&tls, &first_cert));

            let mut writes = [(&cert, &second_cert), (&key, &second_key)];
            if !certificate_first {
                writes.reverse();
            }
            let [(one, text), (other, rest)] = writes;
            fs::write(one, text).unwrap();
            assert!(serves(&tls, &first_cert), "half a pair is not served");
            fs::write(other, rest).unwrap();
            assert!(serves(&tls, &second_cert), "{certificate_first}");
        }
    }

    #[test]
    fn a_missing_file_keeps_the_previous_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let (cert, key) = (dir.path().join("tls.crt"), dir.path().join("tls.key"));
        let (first_cert, first_key) = pair("first");
        fs::write(&cert, &first_cert).unwrap();
        fs::write(&key, &first_key).unwrap();
        let tls = Reloading::new(cert, key.clone()).unwrap();
        fs::remove_file(&key).unwrap();
        assert!(serves(&tls, &first_cert));
    }
}
