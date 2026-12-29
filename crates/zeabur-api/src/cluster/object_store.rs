//! Downloads of a Velero backup, which Zeabur streams to the browser so that no signed URL, key or
//! bucket address reaches the page.
//!
//! Velero signs a URL for a backup's contents [velero-download]. A location that encrypts with a
//! customer key (SSE-C) signs the key's headers too, so the request must send them: the algorithm,
//! the key in base64 and its MD5 digest in base64 [s3-ssec]. Zeabur reads the key from Velero's
//! Secret as the person.
//!
//! A URL is fetched only when its host is the location's endpoint, so a changed status cannot
//! send Zeabur's requests elsewhere, and only at addresses the server may reach
//! ([`Reach`]).
//!
//! [velero-download]: https://velero.io/docs/v1.17/api-types/downloadrequest/
//! [s3-ssec]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/ServerSideEncryptionCustomerKeys.html

use std::time::Duration;

use axum::http::{self, HeaderName, HeaderValue, Request, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use http_body_util::Empty;
use hyper_util::client::legacy::Client;
use md5::{Digest as _, Md5};
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_http::{self, Connector, IDLE, Reach, Tls, connector, describe, pooled};

use crate::cluster::s3::Said;
use crate::error::ApiError;

/// How long the store may take to start answering.
const FIRST_BYTE: Duration = Duration::from_secs(30);

/// A client for backup buckets.
#[derive(Clone)]
pub struct Fetcher {
    client: Result<Client<Connector, Empty<Bytes>>, String>,
    reach: Reach,
    /// The server's own extra CAs, which a location with its own CA trusts too.
    trusted_ca: Option<Vec<u8>>,
}

impl std::fmt::Debug for Fetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fetcher")
            .field("reach", &self.reach)
            .finish_non_exhaustive()
    }
}

impl Fetcher {
    /// A client that connects where `reach` allows and trusts what `tls` trusts, which is the
    /// platform's roots and `trusted_ca`.
    #[must_use]
    pub fn new(reach: Reach, tls: &Tls, trusted_ca: Option<Vec<u8>>) -> Self {
        Self {
            client: tls
                .as_ref()
                .map(|tls| pooled(connector(reach.clone(), tls), IDLE))
                .map_err(Clone::clone),
            reach,
            trusted_ca,
        }
    }

    /// This client, trusting the PEM `ca` as well.
    pub(crate) fn trusting(&self, ca: &[u8]) -> Self {
        let bundle = [self.trusted_ca.as_deref().unwrap_or_default(), b"\n", ca].concat();
        Self::new(
            self.reach.clone(),
            &zeabur_http::tls(Some(&bundle)),
            Some(bundle),
        )
    }

    /// `GET url` with `headers`, answered once the store sends its status line.
    pub(crate) async fn get(
        &self,
        url: &str,
        headers: Vec<(HeaderName, HeaderValue)>,
    ) -> Result<Response<axum::body::Body>, String> {
        let client = self.client.as_ref().map_err(Clone::clone)?;
        let uri: http::Uri = url.parse().map_err(|e| format!("{e}"))?;
        let mut request = Request::get(uri).header(http::header::USER_AGENT, "zeabur");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let request = request.body(Empty::new()).map_err(|e| e.to_string())?;
        tokio::time::timeout(FIRST_BYTE, client.request(request))
            .await
            .map_err(|_elapsed| "the store did not answer in time".to_owned())?
            .map(|response| response.map(axum::body::Body::new))
            .map_err(|e| describe(&e))
    }
}

/// The host and port of `url`, lowercase.
pub(crate) fn authority(url: &str) -> Option<String> {
    let uri: http::Uri = url.parse().ok()?;
    let host = uri.host()?.to_ascii_lowercase();
    Some(match uri.port_u16() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// The headers that send the customer key `key` with a request (SSE-C) [s3-ssec].
///
/// [s3-ssec]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/ServerSideEncryptionCustomerKeys.html
pub(crate) fn customer_key_headers(key: &[u8]) -> Vec<(HeaderName, HeaderValue)> {
    let sensitive = |value: String| {
        let mut value = HeaderValue::from_str(&value).unwrap_or(HeaderValue::from_static(""));
        value.set_sensitive(true);
        value
    };
    vec![
        (
            HeaderName::from_static("x-amz-server-side-encryption-customer-algorithm"),
            HeaderValue::from_static("AES256"),
        ),
        (
            HeaderName::from_static("x-amz-server-side-encryption-customer-key"),
            sensitive(STANDARD.encode(key)),
        ),
        (
            HeaderName::from_static("x-amz-server-side-encryption-customer-key-md5"),
            sensitive(STANDARD.encode(Md5::digest(key))),
        ),
    ]
}

/// The body at `url`, fetched with `headers`, or a problem naming `place` and what was asked
/// for (`asked`: "for the backup's contents"). A store refuses an object made with another
/// customer key than the one in `headers` with `403 AccessDenied`: see [`made_with_another_key`].
pub(crate) async fn fetched(
    fetcher: &Fetcher,
    url: &str,
    headers: Vec<(HeaderName, HeaderValue)>,
    place: &str,
    asked: &str,
) -> Result<axum::body::Body, ApiError> {
    let unavailable = |detail: String| ApiError::from(Problem::new(Kind::Unavailable, detail));
    let keyed = !headers.is_empty();
    let answer = fetcher
        .get(url, headers)
        .await
        .map_err(|e| unavailable(format!("{place} could not be reached: {e}")))?;
    let status = answer.status();
    if status.is_success() {
        return Ok(answer.into_body());
    }
    if keyed && status == http::StatusCode::FORBIDDEN {
        let said = axum::body::to_bytes(answer.into_body(), ERROR_BYTES).await;
        if said.is_ok_and(|said| Said::of(&said).code == "AccessDenied") {
            return Err(another_key());
        }
    }
    Err(unavailable(format!("{place} answered {status} {asked}.")))
}

/// The most bytes read of a store's error.
const ERROR_BYTES: usize = 64 << 10;
/// The [`Problem::code`] of a backup that the current key does not read.
const ANOTHER_KEY: &str = "backup_key";

fn another_key() -> ApiError {
    let mut problem = Problem::new(
        Kind::Conflict,
        "This backup was made with another backup key, so the storage refuses to open it.",
    );
    problem.summary = Message::new("problem.summary.backupKey");
    problem.code = Some(ANOTHER_KEY.to_owned());
    problem.fix_for_occasion(
        "Put the key it was made with back in Velero's settings, then try again.",
        Message::new("problem.conflict.fix.backupKey"),
    );
    ApiError::from(problem)
}

/// Whether `error` says that the backup needs another key than the location has now.
pub(crate) fn made_with_another_key(error: &ApiError) -> bool {
    error.0.code.as_deref() == Some(ANOTHER_KEY)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// The known value is the digest of "abc" in the test suite of RFC 1321.
    #[test]
    fn the_customer_keys_headers_carry_its_md5_digest() {
        let digest = customer_key_headers(b"abc")
            .into_iter()
            .find(|(name, _)| name.as_str().ends_with("-md5"))
            .map(|(_, value)| value);
        assert_eq!(
            digest,
            Some(HeaderValue::from_static("kAFQmDzST7DWlj99KOF/cg=="))
        );
    }

    #[test]
    fn only_the_endpoints_host_and_port_are_compared() {
        assert_eq!(
            authority("http://SeaweedFS.storage:8333/b/k?x=1").as_deref(),
            Some("seaweedfs.storage:8333")
        );
        assert_eq!(
            authority("https://r2.example.com/b").as_deref(),
            Some("r2.example.com")
        );
    }

    /// The extra CA reaches the store's client, and it does not open an address the reach
    /// refuses.
    #[tokio::test]
    async fn the_store_trusts_the_extra_ca_and_still_refuses_link_local_addresses() {
        let broken = Fetcher::new(
            Reach::Public(Arc::default()),
            &zeabur_http::tls(Some(b"not a certificate")),
            None,
        );
        let error = broken.get("https://s3.example.com/b/k", Vec::new()).await;
        assert!(
            error.as_ref().is_err_and(|e| e.contains("PEM")),
            "{:?}",
            error.map(|r| r.status())
        );
        let store = Fetcher::new(Reach::Public(Arc::default()), &zeabur_http::tls(None), None);
        let refused = store.get("https://169.254.169.254/b/k", Vec::new()).await;
        assert!(
            refused
                .as_ref()
                .is_err_and(|e| e.contains("169.254.169.254")),
            "{:?}",
            refused.map(|r| r.status())
        );
    }

    async fn fetch_over_tls(extra_ca: Option<&str>) -> Result<u16, String> {
        let address = zeabur_test_support::tls::serve().await;
        let store = Fetcher::new(
            Reach::Any,
            &zeabur_http::tls(extra_ca.map(str::as_bytes)),
            None,
        );
        store
            .get(&format!("https://{address}/b/k"), Vec::new())
            .await
            .map(|response| response.status().as_u16())
    }

    #[tokio::test]
    async fn the_store_trusts_only_the_trusted_ca_that_signed_the_certificate() {
        use zeabur_test_support::tls::{ca_a, ca_b};

        assert_eq!(fetch_over_tls(Some(ca_a())).await, Ok(200));
        assert!(fetch_over_tls(Some(ca_b())).await.is_err());
        assert!(fetch_over_tls(None).await.is_err());
    }
}
