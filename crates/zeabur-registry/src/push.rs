//! Pushing an uploaded folder to the registry as an OCI artifact, the form Zeabur Builder
//! downloads [archive-source].
//!
//! The registry takes the folder's gzip tar as the one layer, in chunks and in order, then the
//! empty config blob and a manifest that names both. The manifest gets a tag, so that a registry
//! which removes untagged manifests keeps it [oci-push]. The registry checks the layer's digest.
//!
//! Zeabur keeps nothing between two chunks: the client holds the `Session`. Zeabur reads a chunk
//! whole before it sends it, because zot drops the upload when a chunk breaks off [zot-patch]. A
//! chunk is small, so this memory is bounded.
//!
//! The specification has no request that cancels an upload, and the token does not allow a delete.
//! The registry removes an upload that nobody ends: zot does so after its `gcDelay`.
//!
//! The token only ever goes to the registry it was issued for: a `Location` that names another
//! origin or another repository is refused.
//!
//! # References
//!
//! - [archive-source] Zeabur Builder, "Archive sources," `docs/archive-source.md`.
//! - [oci-push] Open Container Initiative, "Distribution Specification v1.1.1: Pushing blobs and
//!   manifests." <https://github.com/opencontainers/distribution-spec/blob/v1.1.1/spec.md#push>
//! - [zot-patch] zot v2.1.24, `PatchBlobUpload` in `pkg/api/routes.go`.
//!
//! [archive-source]: https://github.com/zeabur-oss/builder/blob/main/docs/archive-source.md
//! [oci-push]: https://github.com/opencontainers/distribution-spec/blob/v1.1.1/spec.md#push
//! [zot-patch]: https://github.com/project-zot/zot/blob/v2.1.24/pkg/api/routes.go

use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt as _, Full, Limited};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::json;
use zeabur_http::{Connector, Reach, Tls, connector, describe};

/// The largest compressed folder, as Zeabur Builder's download allows.
pub const MAX_LAYER: u64 = 256 * 1024 * 1024;
/// The size of a chunk, unless the registry asks for larger ones.
const CHUNK: usize = 5 * 1024 * 1024;
/// The largest chunk, which Zeabur holds in memory.
pub const MAX_CHUNK: usize = 16 * 1024 * 1024;

const ARTIFACT_TYPE: &str = "application/vnd.zeabur.source.v1+tar";
const LAYER_TYPE: &str = "application/vnd.oci.image.layer.v1.tar+gzip";
const EMPTY_TYPE: &str = "application/vnd.oci.empty.v1+json";
const MANIFEST_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";
/// The digest of `{}`, the empty config.
const EMPTY_DIGEST: &str =
    "sha256:44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";
const QUICK: Duration = Duration::from_secs(30);
/// How long one chunk may take, also through a port-forward over a slow line.
const TRANSFER: Duration = Duration::from_mins(5);
const ANSWER_LIMIT: usize = 64 * 1024;

/// The build registry, as the administrator set it. Its one constructor takes what the
/// administrator set, so nothing that a project holds decides where a push connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRegistry {
    /// `builds.registry`.
    name: String,
    /// Scheme, host and port.
    origin: String,
}

impl BuildRegistry {
    /// The registry `name` of `builds.registry`, reached at `upload_address` when that is set. A
    /// bare host is reached over HTTPS, except loopback where `reach` is
    /// any address.
    ///
    /// # Errors
    ///
    /// An address that is not the host and port of a registry.
    pub fn of(name: &str, upload_address: Option<&str>, reach: &Reach) -> Result<Self, String> {
        let origin = origin(upload_address.unwrap_or(name), reach)?;
        Ok(Self {
            name: name.to_owned(),
            origin,
        })
    }

    /// `builds.registry`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

fn origin(address: &str, reach: &Reach) -> Result<String, String> {
    let url = if address.starts_with("http://") || address.starts_with("https://") {
        address.to_owned()
    } else {
        let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
        let local = *reach == Reach::Any && matches!(host, "localhost" | "127.0.0.1");
        format!("{}://{address}", if local { "http" } else { "https" })
    };
    let uri: http::Uri = url.parse().map_err(|e| format!("{address}: {e}"))?;
    match (uri.scheme_str(), uri.authority()) {
        (Some(scheme), Some(host))
            if uri.path() == "/" && uri.query().is_none() && !host.as_str().contains('@') =>
        {
            Ok(format!("{scheme}://{host}"))
        }
        _ => Err(format!("{address} is not the host and port of a registry")),
    }
}

/// Where and how to push.
#[derive(Debug)]
pub struct Target {
    /// The build registry.
    pub registry: BuildRegistry,
    /// `<namespace>/<build>/source`.
    pub repository: String,
    /// The bearer token of the upload Secret.
    pub token: SecretString,
    /// The PEM CA the build registry's catalog component publishes, trusted for this push only.
    pub ca: Option<Vec<u8>>,
}

impl Target {
    /// Where the uploads of the repository are.
    fn uploads(&self) -> String {
        format!(
            "{}/v2/{}/blobs/uploads/",
            self.registry.origin, self.repository
        )
    }

    fn session(&self, session: &Session) -> String {
        format!("{}{}", self.uploads(), session.0)
    }
}

/// An upload the registry has open, as the end of its URL: the ID, and the query that some
/// registries add. The client holds it between two requests, so it names neither the registry nor
/// the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session(String);

impl Session {
    /// `text` as a `Session`, or `None` when it could name anything but an upload.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (id, query) = text.split_once('?').unwrap_or((text, ""));
        let id_valid = !matches!(id, "" | "." | "..")
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~=".contains(&b));
        let query_valid = query
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~=&%+".contains(&b));
        (id_valid && query_valid && text.len() <= 4096).then(|| Self(text.to_owned()))
    }

    /// The upload that the `Location` of `answer` names, which must be one of `target`.
    fn of(answer: &Answer, target: &Target) -> Result<Self, PushError> {
        let location = location(answer, &target.registry.origin)?;
        location
            .strip_prefix(&target.uploads())
            .and_then(Self::parse)
            .ok_or_else(|| {
                PushError::Unexpected("the registry pointed the upload to another address".into())
            })
    }

    /// The text the client holds.
    #[must_use]
    pub fn into_text(self) -> String {
        self.0
    }
}

/// An upload that was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// The upload.
    pub session: Session,
    /// The size of each chunk but the last.
    pub chunk: usize,
}

/// Why the push failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushError {
    /// The registry refused the token.
    Refused,
    /// The registry does not have the upload, or not all of what came before.
    Lost,
    /// No answer, or none in time.
    Unreachable(String),
    /// An answer Zeabur cannot use.
    Unexpected(String),
}

/// The registry client of uploads.
#[derive(Clone)]
pub struct Pusher {
    client: Result<Client<Connector, Full<Bytes>>, String>,
    reach: Reach,
    /// The server's own extra CAs, which a push with its own CA trusts too.
    trusted_ca: Option<Vec<u8>>,
}

impl std::fmt::Debug for Pusher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pusher")
            .field("reach", &self.reach)
            .finish_non_exhaustive()
    }
}

/// One request to the registry.
struct Call<'a> {
    method: Method,
    url: &'a str,
    content_type: Option<&'a str>,
    /// `Content-Range`, as the specification writes it: the first and the last byte.
    range: Option<String>,
    body: Bytes,
}

impl<'a> Call<'a> {
    const fn new(method: Method, url: &'a str) -> Self {
        Self {
            method,
            url,
            content_type: None,
            range: None,
            body: Bytes::new(),
        }
    }

    fn blob(mut self, body: Bytes) -> Self {
        self.content_type = Some("application/octet-stream");
        self.body = body;
        self
    }
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
}

impl Pusher {
    /// A client that connects where `reach` allows and trusts what `tls` trusts, which is the
    /// platform's roots and `trusted_ca`.
    #[must_use]
    pub fn new(reach: Reach, tls: &Tls, trusted_ca: Option<Vec<u8>>) -> Self {
        Self {
            client: client(reach.clone(), tls),
            reach,
            trusted_ca,
        }
    }

    /// This pusher, trusting the CA of `target` as well.
    fn trusting(&self, target: &Target) -> Self {
        let Some(ca) = target.ca.as_deref() else {
            return self.clone();
        };
        let bundle = [self.trusted_ca.as_deref().unwrap_or_default(), b"\n", ca].concat();
        Self {
            client: client(self.reach.clone(), &zeabur_http::tls(Some(&bundle))),
            reach: self.reach.clone(),
            trusted_ca: None,
        }
    }

    /// Which addresses this pusher may connect to.
    #[must_use]
    pub const fn reach(&self) -> &Reach {
        &self.reach
    }

    async fn call(&self, target: &Target, call: Call<'_>) -> Result<Answer, PushError> {
        let Call {
            method,
            url,
            content_type,
            range,
            body,
        } = call;
        let client = self
            .client
            .as_ref()
            .map_err(|e| PushError::Unreachable(e.clone()))?;
        let url = within(&target.registry.origin, url)?;
        let uri: http::Uri = url
            .parse()
            .map_err(|e: http::uri::InvalidUri| PushError::Unexpected(e.to_string()))?;
        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {}", target.token.expose_secret()))
                .map_err(|e| PushError::Unexpected(e.to_string()))?;
        authorization.set_sensitive(true);
        let deadline = if method == Method::PATCH {
            TRANSFER
        } else {
            QUICK
        };
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::USER_AGENT, "zeabur")
            .header(header::AUTHORIZATION, authorization)
            .header(header::CONTENT_LENGTH, body.len());
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }
        if let Some(range) = range {
            request = request.header(header::CONTENT_RANGE, range);
        }
        let request = request
            .body(Full::new(body))
            .map_err(|e| PushError::Unexpected(e.to_string()))?;
        let exchange = async {
            let response = client
                .request(request)
                .await
                .map_err(|e| PushError::Unreachable(describe(&e)))?;
            let (parts, body) = response.into_parts();
            Limited::new(body, ANSWER_LIMIT)
                .collect()
                .await
                .map_err(|e| PushError::Unexpected(e.to_string()))?;
            Ok(Answer {
                status: parts.status,
                headers: parts.headers,
            })
        };
        tokio::time::timeout(deadline, exchange)
            .await
            .map_err(|_elapsed| {
                PushError::Unreachable("the registry did not answer in time".to_owned())
            })?
    }

    /// Starts the upload of a folder.
    ///
    /// # Errors
    ///
    /// [`PushError`] says why.
    pub async fn start(&self, target: &Target) -> Result<Started, PushError> {
        self.trusting(target).open(target).await
    }

    async fn open(&self, target: &Target) -> Result<Started, PushError> {
        let answer = self
            .call(target, Call::new(Method::POST, &target.uploads()))
            .await?;
        expect(&answer, &[StatusCode::ACCEPTED])?;
        let least = answer
            .headers
            .get("oci-chunk-min-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or_default();
        if least > MAX_CHUNK {
            return Err(PushError::Unexpected(format!(
                "it takes only chunks of {least} bytes or more"
            )));
        }
        Ok(Started {
            session: Session::of(&answer, target)?,
            chunk: least.max(CHUNK),
        })
    }

    /// Sends the bytes of the folder from `start` on, and returns where the upload goes on.
    ///
    /// A chunk that the registry already has is no error: its answer was lost.
    ///
    /// # Errors
    ///
    /// [`PushError`] says why.
    pub async fn chunk(
        &self,
        target: &Target,
        session: &Session,
        start: u64,
        bytes: Bytes,
    ) -> Result<Session, PushError> {
        let pusher = self.trusting(target);
        let url = target.session(session);
        let end = start + bytes.len() as u64;
        let answer = pusher
            .call(
                target,
                Call {
                    range: Some(format!("{start}-{}", end.saturating_sub(1))),
                    ..Call::new(Method::PATCH, &url).blob(bytes)
                },
            )
            .await?;
        if answer.status == StatusCode::NOT_FOUND {
            return Err(PushError::Lost);
        }
        if answer.status == StatusCode::RANGE_NOT_SATISFIABLE {
            let status = pusher.call(target, Call::new(Method::GET, &url)).await?;
            return if status.status == StatusCode::NO_CONTENT && received(&status) == Some(end) {
                Session::of(&status, target)
            } else {
                Err(PushError::Lost)
            };
        }
        expect(&answer, &[StatusCode::ACCEPTED])?;
        Session::of(&answer, target)
    }

    /// Ends the upload of the folder with the digest `layer` and `size` bytes, and names it in a
    /// Zeabur source artifact under `tag`. It can be sent again when its answer was lost.
    ///
    /// # Errors
    ///
    /// [`PushError`] says why.
    pub async fn finish(
        &self,
        target: &Target,
        session: &Session,
        layer: &str,
        size: u64,
        tag: &str,
    ) -> Result<(), PushError> {
        let pusher = self.trusting(target);
        let ended = pusher.end(target, session, layer, Bytes::new()).await?;
        // The upload is gone when an earlier request ended it. The registry refuses the manifest
        // below when it does not have the layer.
        if ended.status == StatusCode::BAD_REQUEST
            || ended.status == StatusCode::RANGE_NOT_SATISFIABLE
        {
            return Err(PushError::Lost);
        }
        expect(&ended, &[StatusCode::CREATED, StatusCode::NOT_FOUND])?;

        let empty = pusher.open(target).await?.session;
        let answer = pusher
            .end(target, &empty, EMPTY_DIGEST, Bytes::from_static(b"{}"))
            .await?;
        expect(&answer, &[StatusCode::CREATED])?;

        let (manifest, digest) = artifact(layer, size);
        let url = format!(
            "{}/v2/{}/manifests/{tag}",
            target.registry.origin, target.repository
        );
        let answer = pusher
            .call(
                target,
                Call {
                    content_type: Some(MANIFEST_TYPE),
                    body: manifest,
                    ..Call::new(Method::PUT, &url)
                },
            )
            .await?;
        if ended.status == StatusCode::NOT_FOUND && answer.status.is_client_error() {
            return Err(PushError::Lost);
        }
        expect(&answer, &[StatusCode::CREATED])?;
        if let Some(said) = answer
            .headers
            .get("docker-content-digest")
            .and_then(|v| v.to_str().ok())
            && said != digest
        {
            return Err(PushError::Unexpected(format!(
                "the registry stored the manifest as {said}, not {digest}"
            )));
        }
        Ok(())
    }

    /// Ends the upload `session` with the last bytes `rest`, as the blob `digest`.
    async fn end(
        &self,
        target: &Target,
        session: &Session,
        digest: &str,
        rest: Bytes,
    ) -> Result<Answer, PushError> {
        let url = target.session(session);
        let sep = if url.contains('?') { '&' } else { '?' };
        let url = format!("{url}{sep}digest={digest}");
        self.call(target, Call::new(Method::PUT, &url).blob(rest))
            .await
    }
}

/// The manifest of the folder whose archive is the blob `layer`, and its digest: the revision of
/// the run that builds it.
#[must_use]
pub fn artifact(layer: &str, size: u64) -> (Bytes, String) {
    let manifest = json!({
        "schemaVersion": 2,
        "mediaType": MANIFEST_TYPE,
        "artifactType": ARTIFACT_TYPE,
        "config": {"mediaType": EMPTY_TYPE, "digest": EMPTY_DIGEST, "size": 2},
        "layers": [{"mediaType": LAYER_TYPE, "digest": layer, "size": size}],
    })
    .to_string();
    let digest = crate::digest_of(manifest.as_bytes());
    (Bytes::from(manifest), digest)
}

/// The bytes the registry has of an upload, from the `Range` of its answer: `0-<last byte>`.
fn received(answer: &Answer) -> Option<u64> {
    let range = answer.headers.get(header::RANGE)?.to_str().ok()?;
    let last = range.strip_prefix("0-")?.parse::<u64>().ok()?;
    last.checked_add(1)
}

fn client(reach: Reach, tls: &Tls) -> Result<Client<Connector, Full<Bytes>>, String> {
    tls.as_ref()
        .map(|tls| {
            Client::builder(TokioExecutor::new())
                .pool_max_idle_per_host(0)
                .build(connector(reach, tls))
        })
        .map_err(Clone::clone)
}

fn expect(answer: &Answer, accepted: &[StatusCode]) -> Result<(), PushError> {
    if accepted.contains(&answer.status) {
        Ok(())
    } else if matches!(
        answer.status,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        Err(PushError::Refused)
    } else {
        Err(PushError::Unexpected(format!(
            "the registry answered {}",
            answer.status
        )))
    }
}

/// The `Location` of the answer, as an absolute URL on `base`'s origin.
fn location(answer: &Answer, base: &str) -> Result<String, PushError> {
    let value = answer
        .headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| PushError::Unexpected("the registry gave no upload location".to_owned()))?;
    within(base, value)
}

/// `url` as an absolute URL, which must be on `base`'s origin: the token goes nowhere else.
fn within(base: &str, url: &str) -> Result<String, PushError> {
    if url.starts_with('/') && !url.starts_with("//") {
        return Ok(format!("{base}{url}"));
    }
    match url.strip_prefix(base) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') => {
            Ok(url.to_owned())
        }
        _ => Err(PushError::Unexpected(
            "the registry pointed the upload to another address".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn the_registry_is_a_host_and_a_port_and_nothing_else() {
        let at = |address: &str, reach| origin(address, &reach).ok();
        for (address, reach, expected) in [
            (
                "zot.zot.svc:5000",
                Reach::Public(Arc::default()),
                "https://zot.zot.svc:5000",
            ),
            (
                "https://127.0.0.1:4242",
                Reach::Any,
                "https://127.0.0.1:4242",
            ),
            ("127.0.0.1:4242", Reach::Any, "http://127.0.0.1:4242"),
            (
                "127.0.0.1:4242",
                Reach::Public(Arc::default()),
                "https://127.0.0.1:4242",
            ),
            (
                "https://registry.test/",
                Reach::Public(Arc::default()),
                "https://registry.test",
            ),
        ] {
            assert_eq!(at(address, reach).as_deref(), Some(expected), "{address}");
        }
        for refused in [
            "https://registry.test/v2/other",
            "https://registry.test?a=b",
            "https://person@registry.test",
            "registry.test/team",
            "",
        ] {
            assert_eq!(at(refused, Reach::Any), None, "{refused}");
        }
    }

    #[test]
    fn a_location_on_another_origin_never_gets_the_token() {
        let base = "https://zot.zot.svc:5000";
        assert_eq!(
            within(base, "/v2/a/b/blobs/uploads/1?_state=x").as_deref(),
            Ok("https://zot.zot.svc:5000/v2/a/b/blobs/uploads/1?_state=x")
        );
        assert!(within(base, "https://zot.zot.svc:5000/v2/a").is_ok());
        for other in [
            "https://evil.example/v2/a",
            "https://zot.zot.svc:50001/v2/a",
            "https://zot.zot.svc:5000.evil.example/v2/a",
            "http://zot.zot.svc:5000/v2/a",
            "//evil.example/v2/a",
        ] {
            assert!(within(base, other).is_err(), "{other}");
        }
    }

    #[test]
    fn a_session_from_the_client_stays_in_the_uploads_of_the_repository() {
        for taken in [
            "0b7e6a4e-9d0c-4d52-8f0c-5f6f7b6b2b7a",
            "session_1?_state=eyJ-_A%3D%3D&more=1",
        ] {
            assert_eq!(
                Session::parse(taken).map(Session::into_text).as_deref(),
                Some(taken)
            );
        }
        let long = "a".repeat(4097);
        for refused in [
            "",
            ".",
            "..",
            "?_state=x",
            "../../other/blobs/uploads/1",
            "1/../../manifests/latest",
            "%2e%2e%2f1",
            "..%2f1",
            "1\\..\\2",
            "1#x",
            "1?a=b#x",
            "1?next=/v2/other",
            "1\r\nauthorization: x",
            "//evil.example/1",
            "https://evil.example/1",
            "@evil.example",
            &long,
        ] {
            assert_eq!(Session::parse(refused), None, "{refused}");
        }
    }
}
