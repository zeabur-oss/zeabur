//! The one outbound HTTP client: hyper over rustls with aws-lc-rs and the platform's trust
//! roots, the stack kube-rs already ships, with the proxy variables and the address guard.
//!
//! # Where it may connect
//!
//! In the cluster, Zeabur's pod reaches addresses a person may not, so the server's client
//! ([`Reach::Public`]) refuses loopback, link-local (the cloud metadata service), unspecified,
//! multicast and broadcast addresses, whether a name resolves to them or the URL names them, and
//! also as the IPv6 address that stands for such an IPv4 address.
//!
//! Private addresses, the cluster's own included, depend on who names the host:
//!
//! - A setting of an administrator: allowed, since registries and stores live there.
//! - A person, such as the registry of an image ([`Https::for_typed_hosts`]): refused, except for
//!   the hosts that an administrator allows.
//! - The domain of a site ([`Sites`]): only where the site is served.
//!
//! # Through a proxy
//!
//! The client reads `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` (either case) and
//! tunnels with `CONNECT` ([`Proxies`]). Local addresses are never sent to a proxy. The proxy hop
//! is not guarded, since an administrator chose it, but the target is: it is checked before a
//! direct connection or a `CONNECT`, and the tunnel is opened to the address that was checked, so
//! a proxy that resolves the name differently cannot lead the connection elsewhere. TLS and the
//! HTTP `Host` still use the name.

#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{self, Request, Response};
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::Incoming;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;

mod connect;
mod site;

pub use connect::{Connector, PrivateHost, Proxies, Resolver, connector, connector_with};
pub use site::{Answered, Sites, Unanswered};

/// How long one exchange may take, connection included.
pub const DEADLINE: Duration = Duration::from_secs(5);
/// How many redirects [`Https::download`] follows; a GitHub release asset redirects once.
pub const REDIRECTS: usize = 5;
/// How long a connection may sit unused in the pool.
pub const IDLE: Duration = Duration::from_secs(30);
/// How many unused connections the pool keeps per host.
pub const IDLE_PER_HOST: usize = 2;

/// Which addresses the client may connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Any: `zeaburctl ui`, on the person's own machine.
    Any,
    /// Not loopback, link-local, unspecified, multicast or broadcast: the in-cluster server.
    Public,
}

/// An HTTPS client.
#[derive(Clone)]
pub struct Https {
    client: Client<Connector, Full<Bytes>>,
    reach: Reach,
}

impl std::fmt::Debug for Https {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Https")
            .field("reach", &self.reach)
            .finish_non_exhaustive()
    }
}

impl Https {
    /// A client that connects where `reach` allows, trusting what `tls` trusts, through the
    /// proxy the environment names.
    #[must_use]
    pub fn new(reach: Reach, tls: &Arc<rustls::ClientConfig>) -> Self {
        Self::with_proxies(reach, tls, Proxies::from_env())
    }

    /// [`Self::new`] with the proxies given instead of the environment's.
    #[must_use]
    pub fn with_proxies(reach: Reach, tls: &Arc<rustls::ClientConfig>, proxies: Proxies) -> Self {
        let client = pooled(connector_with(reach, tls, proxies), IDLE);
        Self { client, reach }
    }

    /// [`Self::new`] for hosts that a person types. [`Reach::Public`] then refuses a private
    /// address, unless `allowed` has its host and port.
    #[must_use]
    pub fn for_typed_hosts(
        reach: Reach,
        tls: &Arc<rustls::ClientConfig>,
        allowed: Arc<[PrivateHost]>,
    ) -> Self {
        let connector = connector_with(reach, tls, Proxies::from_env()).allowing(allowed);
        Self {
            client: pooled(connector, IDLE),
            reach,
        }
    }

    /// Which addresses this client may connect to.
    #[must_use]
    pub const fn reach(&self) -> Reach {
        self.reach
    }

    /// Sends `request` and returns the answer once its head arrives. The caller reads the body
    /// and bounds the time.
    ///
    /// # Errors
    ///
    /// The URL names an address the client may not reach, or the exchange fails; the message
    /// names the innermost cause.
    pub async fn request(
        &self,
        request: Request<Full<Bytes>>,
    ) -> Result<Response<Incoming>, Failed> {
        refuse_named(self.reach, request.uri())?;
        self.client.request(request).await.map_err(|e| Failed {
            private: connect::is_not_allowed(&e),
            why: describe(&e),
        })
    }

    /// Sends `request` and reads at most `limit` bytes of the answer, whatever its status, within
    /// [`DEADLINE`]; the status and the body.
    ///
    /// # Errors
    ///
    /// As [`Self::request`], and when the answer is too long or late.
    pub async fn exchange(
        &self,
        request: Request<Full<Bytes>>,
        limit: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        let (status, _, body) = self.exchange_with_headers(request, limit).await?;
        Ok((status, body))
    }

    /// [`Self::exchange`], with the answer's headers.
    ///
    /// # Errors
    ///
    /// As [`Self::exchange`].
    pub async fn exchange_with_headers(
        &self,
        request: Request<Full<Bytes>>,
        limit: usize,
    ) -> Result<(u16, http::HeaderMap, Vec<u8>), String> {
        within(DEADLINE, self.read(request, limit)).await
    }

    /// `GET url`'s body, following at most [`REDIRECTS`] redirects to HTTPS URLs, reading at most
    /// `limit` bytes of each answer, all within `deadline`. For files larger or slower than
    /// [`Self::exchange`] allows, such as a release asset.
    ///
    /// # Errors
    ///
    /// As [`Self::exchange`], and when a URL is not HTTPS, the answer is neither `200` nor a
    /// redirect, or the redirects do not end.
    pub async fn download(
        &self,
        url: &str,
        limit: usize,
        deadline: Duration,
    ) -> Result<Vec<u8>, String> {
        within(deadline, async {
            let mut url = url.to_owned();
            for _ in 0..=REDIRECTS {
                let uri: http::Uri = url
                    .parse()
                    .map_err(|_e| format!("{} is not a URL", named(&url)))?;
                if uri.scheme() != Some(&http::uri::Scheme::HTTPS) {
                    return Err(format!("{} is not an HTTPS URL", named(&url)));
                }
                let request = Request::get(uri.clone())
                    .header(http::header::USER_AGENT, "zeabur")
                    .body(Full::default())
                    .map_err(|e| e.to_string())?;
                let (status, headers, body) = self.read(request, limit).await?;
                match status {
                    200 => return Ok(body),
                    301 | 302 | 303 | 307 | 308 => {
                        let location = headers
                            .get(http::header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                            .ok_or_else(|| {
                                format!("{} redirects without a Location", named(&url))
                            })?;
                        url = resolve(&uri, location)?;
                    }
                    _ => return Err(format!("{} answered {status}", named(&url))),
                }
            }
            Err(format!(
                "{} redirects more than {REDIRECTS} times",
                named(&url)
            ))
        })
        .await
    }

    /// Sends `request` and reads at most `limit` bytes of the answer, with no time bound.
    async fn read(
        &self,
        request: Request<Full<Bytes>>,
        limit: usize,
    ) -> Result<(u16, http::HeaderMap, Vec<u8>), String> {
        let response = self.request(request).await?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = Limited::new(response.into_body(), limit)
            .collect()
            .await
            .map_err(|e| e.to_string())?
            .to_bytes()
            .to_vec();
        Ok((status, headers, body))
    }
}

/// Why a request got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// The innermost cause.
    pub why: String,
    /// The host has a private address, and no administrator allows it.
    pub private: bool,
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self {
            why,
            private: false,
        }
    }
}

impl From<Failed> for String {
    fn from(failed: Failed) -> Self {
        failed.why
    }
}

/// `exchange`, failed when it takes longer than `deadline`.
async fn within<T>(
    deadline: Duration,
    exchange: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(deadline, exchange)
        .await
        .map_err(|_elapsed| "the server did not answer in time".to_owned())?
}

/// How a message names `url`: its scheme, host and path.
#[must_use]
pub fn named(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    url.split_once("//").map_or_else(
        || url.to_owned(),
        |(scheme, rest)| {
            let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let host = authority.rsplit('@').next().unwrap_or_default();
            format!("{scheme}//{host}{path}")
        },
    )
}

/// The URL a `Location` names from `base`: as it is when it names a scheme, or on `base`'s scheme
/// and host when it starts with `//` or `/`.
///
/// # Errors
///
/// Another relative reference, which Zeabur does not join.
fn resolve(base: &http::Uri, location: &str) -> Result<String, String> {
    let scheme = base.scheme_str().unwrap_or("https");
    let authority = base.authority().map_or("", http::uri::Authority::as_str);
    if location.contains("://") {
        Ok(location.to_owned())
    } else if let Some(rest) = location.strip_prefix("//") {
        Ok(format!("{scheme}://{rest}"))
    } else if location.starts_with('/') {
        Ok(format!("{scheme}://{authority}{location}"))
    } else {
        Err(format!(
            "{} redirects to {}, which Zeabur does not follow",
            named(&base.to_string()),
            named(location)
        ))
    }
}

/// What a trust policy's clients share: its TLS configuration, or why there is none.
pub type Tls = Result<Arc<rustls::ClientConfig>, String>;

/// The TLS configuration for the platform's trust roots and the certificates of the PEM bundle
/// `extra_ca`; one per trust policy, shared by its clients.
///
/// # Errors
///
/// When `extra_ca` is not a PEM certificate bundle, or TLS cannot be set up.
pub fn tls(extra_ca: Option<&[u8]>) -> Tls {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let extra = match extra_ca {
        Some(pem) => {
            let roots = CertificateDer::pem_slice_iter(pem)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("not a PEM certificate bundle: {e}"))?;
            if roots.is_empty() {
                return Err("not a PEM certificate bundle: no certificate in it".to_owned());
            }
            roots
        }
        None => Vec::new(),
    };
    let verifier =
        rustls_platform_verifier::Verifier::new_with_extra_roots(extra, Arc::clone(&provider))
            .map_err(|e| e.to_string())?;
    Ok(Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth(),
    ))
}

/// A client over `connector` that closes a connection left unused for `idle`.
#[must_use]
pub fn pooled<B>(connector: Connector, idle: Duration) -> Client<Connector, B>
where
    B: http_body::Body + Send,
    B::Data: Send,
{
    Client::builder(TokioExecutor::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(idle)
        .pool_max_idle_per_host(IDLE_PER_HOST)
        .build(connector)
}

/// Refuses a URL that names an address `reach` does not allow.
///
/// # Errors
///
/// The message names the address.
pub fn refuse_named(reach: Reach, uri: &http::Uri) -> Result<(), String> {
    match uri
        .host()
        .map(|h| h.trim_start_matches('[').trim_end_matches(']'))
        .and_then(|h| h.parse::<IpAddr>().ok())
    {
        Some(ip) if !allowed(reach, ip) => Err(format!("Zeabur does not connect to {ip}")),
        _ => Ok(()),
    }
}

/// The innermost cause, which names what failed (DNS, TLS, a refused address).
#[must_use]
pub fn describe(error: &(dyn std::error::Error + 'static)) -> String {
    let mut source = error;
    while let Some(next) = source.source() {
        source = next;
    }
    source.to_string()
}

/// Whether `reach` allows connecting to `ip`.
#[must_use]
pub const fn allowed(reach: Reach, ip: IpAddr) -> bool {
    match reach {
        Reach::Any => true,
        Reach::Public => match counted(ip) {
            IpAddr::V4(v4) => {
                !(v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast())
            }
            IpAddr::V6(v6) => {
                !(v6.is_loopback()
                    || v6.is_unicast_link_local()
                    || v6.is_unspecified()
                    || v6.is_multicast())
            }
        },
    }
}

/// The address that a check of `ip` looks at, which the connection leads to.
///
/// This is the IPv4 address in an IPv4-mapped address and in one with the well-known prefix
/// `64:ff9b::/96` of NAT64 (RFC 6052, sections 2.1 to 2.3 [rfc6052]). A network's own prefix looks
/// like any other address.
///
/// Section 3.1 forbids that prefix for a private address, and has translators drop it. The check
/// does not rest on the translator.
///
/// [rfc6052]: https://www.rfc-editor.org/rfc/rfc6052
#[must_use]
pub const fn counted(ip: IpAddr) -> IpAddr {
    let ip = ip.to_canonical();
    if let IpAddr::V6(v6) = ip
        && let [0, 0x64, 0xFF, 0x9B, 0, 0, 0, 0, 0, 0, 0, 0, a, b, c, d] = v6.octets()
    {
        return IpAddr::V4(Ipv4Addr::new(a, b, c, d));
    }
    ip
}

#[cfg(test)]
mod tests;
