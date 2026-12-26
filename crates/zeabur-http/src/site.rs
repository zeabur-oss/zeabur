//! One request to a web site, to learn whether it answers and how soon.
//!
//! The person who writes a route chooses the name that is asked, and learns the outcome. So in the
//! cluster this client reaches less than the others: a public address, or a private one on which
//! the route is served. The [`Connector`] checks each address it connects to, so a second DNS
//! answer cannot lead elsewhere.

use std::error::Error;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{Request, Uri};
use http_body_util::Full;
use tokio::time::Instant;

use crate::connect::{ProxyFailure, Resolver};
use crate::{Connector, DEADLINE, IDLE, Proxies, Reach, connector_with, counted, pooled};

/// How a site answered. What it said is not here: the site writes that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    /// The status; a redirect is an answer and is not followed.
    pub status: u16,
    /// The time until the head of the answer arrived, connection included.
    pub after: Duration,
}

/// Why a site did not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    /// Nothing was sent: Zeabur does not connect to its addresses.
    NotAllowed,
    /// The proxy did not open a tunnel, so nothing was sent.
    Proxy,
    /// No answer within [`DEADLINE`].
    Timeout,
    /// Its address refused the connection.
    Refused,
    /// Its certificate is not trusted, or is not for its name.
    Certificate,
    /// Another failure, such as a name that does not resolve.
    Other,
}

/// The client that asks sites.
#[derive(Clone, Debug)]
pub struct Sites {
    connector: Connector,
}

impl Sites {
    /// A client that trusts what `tls` trusts, through the proxy the environment names. With
    /// [`Reach::Public`], it connects to a private address only when the site is served there.
    #[must_use]
    pub fn new(reach: Reach, tls: &Arc<rustls::ClientConfig>) -> Self {
        Self {
            connector: connector_with(reach, tls, Proxies::from_env()),
        }
    }

    /// [`Self::new`] with the proxies and the resolver given instead of the environment's.
    #[must_use]
    pub fn resolving(
        reach: Reach,
        tls: &Arc<rustls::ClientConfig>,
        proxies: Proxies,
        resolve: Resolver,
    ) -> Self {
        Self {
            connector: connector_with(reach, tls, proxies).resolving(resolve),
        }
    }

    /// Sends one `GET` to `uri`, on a connection of its own, and drops the body unread. `served`
    /// has the addresses and names on which the cluster says that the site is served.
    ///
    /// # Errors
    ///
    /// Why there was no answer.
    pub async fn ask(&self, uri: Uri, served: Vec<String>) -> Result<Answered, Unanswered> {
        let request = Request::get(uri)
            .header(http::header::USER_AGENT, "zeabur")
            .header(http::header::CONNECTION, "close")
            .body(Full::<Bytes>::default())
            .map_err(|_e| Unanswered::Other)?;
        let client = pooled(self.connector.clone().served_on(served), IDLE);
        let start = Instant::now();
        let response = tokio::time::timeout(DEADLINE, client.request(request))
            .await
            .map_err(|_elapsed| Unanswered::Timeout)?
            .map_err(|error| why(&error))?;
        Ok(Answered {
            status: response.status().as_u16(),
            after: start.elapsed(),
        })
    }
}

/// The reason behind `error`, by its type: its text can hold what the site sent.
fn why(error: &(dyn Error + 'static)) -> Unanswered {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(error) = error.downcast_ref::<io::Error>() {
            return why_io(error);
        }
        next = error.source();
    }
    Unanswered::Other
}

fn why_io(error: &io::Error) -> Unanswered {
    let inner = error.get_ref();
    if inner
        .and_then(|inner| inner.downcast_ref::<ProxyFailure>())
        .is_some()
    {
        return Unanswered::Proxy;
    }
    if matches!(
        inner.and_then(|inner| inner.downcast_ref::<rustls::Error>()),
        Some(rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented)
    ) {
        return Unanswered::Certificate;
    }
    let kind = error.kind();
    if kind == io::ErrorKind::PermissionDenied {
        Unanswered::NotAllowed
    } else if kind == io::ErrorKind::TimedOut {
        Unanswered::Timeout
    } else if kind == io::ErrorKind::ConnectionRefused {
        Unanswered::Refused
    } else {
        Unanswered::Other
    }
}

/// Whether `ip` is on a private network: RFC 1918, shared address space (RFC 6598) or a unique
/// local address (RFC 4193).
pub(crate) const fn private(ip: IpAddr) -> bool {
    match counted(ip) {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || (a == 100 && b & 0b1100_0000 == 64)
        }
        IpAddr::V6(v6) => v6.is_unique_local(),
    }
}
