//! Certificates made for this test run and a loopback HTTPS server, to test which certificates a
//! client trusts.
//!
//! Two unrelated CAs, [`ca_a`] and [`ca_b`], and a leaf for `localhost`, `127.0.0.1`,
//! `registry.test`, `10.43.0.10` and `host.k3d.internal` (the test machine, as a k3d cluster's
//! nodes reach it) that CA A signed. Each is valid from an hour ago for a day, so none can expire
//! under a checked-in test. The server presents the leaf.

use std::net::SocketAddr;
use std::sync::{Arc, LazyLock};

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use time::{Duration, OffsetDateTime};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

struct Certificates {
    ca_a: String,
    ca_b: String,
    leaf: CertificateDer<'static>,
    leaf_key: Vec<u8>,
}

#[expect(
    clippy::expect_used,
    reason = "a test cannot go on without its certificates"
)]
static CERTIFICATES: LazyLock<Certificates> = LazyLock::new(|| {
    let now = OffsetDateTime::now_utc();
    let valid = |params: &mut CertificateParams| {
        params.not_before = now - Duration::HOUR;
        params.not_after = now + Duration::DAY;
    };
    let ca = |name: &str| {
        let mut params = CertificateParams::default();
        valid(&mut params);
        params.distinguished_name.push(DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let key = KeyPair::generate().expect("CA key");
        let certificate = params.self_signed(&key).expect("CA certificate");
        (certificate.pem(), Issuer::new(params, key))
    };
    let (ca_a, issuer) = ca("Zeabur test CA A");
    let (ca_b, _) = ca("Zeabur test CA B");

    let mut params = CertificateParams::new([
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "registry.test".to_owned(),
        "10.43.0.10".to_owned(),
        "host.k3d.internal".to_owned(),
    ])
    .expect("leaf names");
    valid(&mut params);
    params
        .distinguished_name
        .push(DnType::CommonName, "localhost");
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate().expect("leaf key");
    let leaf = params.signed_by(&key, &issuer).expect("leaf certificate");
    Certificates {
        ca_a,
        ca_b,
        leaf: leaf.der().clone(),
        leaf_key: key.serialize_der(),
    }
});

/// The PEM certificate of CA A, which signed the leaf.
#[must_use]
pub fn ca_a() -> &'static str {
    &CERTIFICATES.ca_a
}

/// The PEM certificate of CA B, which signed nothing.
#[must_use]
pub fn ca_b() -> &'static str {
    &CERTIFICATES.ca_b
}

/// Serves `200 OK` with the body `ok` over TLS on a loopback port, to every client that finishes
/// the handshake; a client that refuses the certificate is dropped. The address is the leaf's
/// `127.0.0.1`.
///
/// # Panics
///
/// When the port cannot be bound.
pub async fn serve() -> SocketAddr {
    serve_answering(|_target| {
        "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok".to_owned()
    })
    .await
}

/// [`serve`], answering each request with what `answer` makes of its request target, such as
/// `/file`.
///
/// # Panics
///
/// When the port cannot be bound.
pub async fn serve_answering(
    answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> SocketAddr {
    serve_requests("127.0.0.1:0", move |target, _body| answer(target)).await
}

/// [`serve_answering`] on `bind`, such as `0.0.0.0:0` for a server a cluster calls, with each
/// request's body as its `Content-Length` gives it.
///
/// # Panics
///
/// When the port cannot be bound.
#[expect(clippy::expect_used, reason = "a test cannot go on without its server")]
pub async fn serve_requests(
    bind: &str,
    answer: impl Fn(&str, &[u8]) -> String + Send + Sync + 'static,
) -> SocketAddr {
    let answer = Arc::new(answer);
    let chain = vec![CERTIFICATES.leaf.clone()];
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(CERTIFICATES.leaf_key.clone()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("protocol versions")
    .with_no_client_auth()
    .with_single_cert(chain, key)
    .expect("server config");
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind(bind).await.expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            let answer = Arc::clone(&answer);
            tokio::spawn(async move {
                let Ok(mut stream) = acceptor.accept(socket).await else {
                    return;
                };
                let (head, body) = read_request(&mut stream).await;
                let target = head.split(' ').nth(1).unwrap_or_default();
                let _written: std::io::Result<()> =
                    stream.write_all(answer(target, &body).as_bytes()).await;
                let _closed: std::io::Result<()> = stream.shutdown().await;
            });
        }
    });
    address
}

/// The head of an HTTP/1.1 request and its body, as long as its `Content-Length` says; what was
/// read when the client stops sending first.
async fn read_request(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> (String, Vec<u8>) {
    let mut read = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        if let Some(end) = read.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(read.get(..end).unwrap_or_default()).into_owned();
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let mut body = read.get(end + 4..).unwrap_or_default().to_vec();
            while body.len() < length {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => body.extend_from_slice(buffer.get(..n).unwrap_or_default()),
                }
            }
            return (head, body);
        }
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => {
                return (String::from_utf8_lossy(&read).into_owned(), Vec::new());
            }
            Ok(n) => read.extend_from_slice(buffer.get(..n).unwrap_or_default()),
        }
    }
}
