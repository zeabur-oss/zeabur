//! Opening a connection: directly or through a `CONNECT` tunnel, with the address guard applied
//! to the target in both cases, then TLS for `https`.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use http::Uri;
use hyper::rt::{Read, ReadBufCursor, Write};
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::site::private;
use crate::{DEADLINE, Reach, allowed, counted, describe};

/// How long an address has to connect before the next one is tried alongside it.
const STAGGER: Duration = Duration::from_millis(250);

/// How much of a proxy's answer to `CONNECT` is read before giving up.
const PROXY_HEAD_LIMIT: usize = 16 * 1024;

/// Which destinations go through which proxy, from the proxy variables.
#[derive(Clone)]
pub struct Proxies(Arc<Matcher>);

impl std::fmt::Debug for Proxies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxies").finish_non_exhaustive()
    }
}

impl Proxies {
    /// `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY`, in either case, with curl's rules
    /// for `NO_PROXY` (domain suffixes, addresses and CIDR ranges). The system's own proxy
    /// settings are not read, so the variables alone decide, as for curl and kubectl.
    #[must_use]
    pub fn from_env() -> Self {
        Self(Arc::new(Matcher::from_env()))
    }

    /// No proxy: every destination is reached directly.
    #[must_use]
    pub fn none() -> Self {
        Self(Arc::new(Matcher::builder().build()))
    }

    /// `proxy` for every destination except those `no_proxy` lists, in the format of `NO_PROXY`.
    #[must_use]
    pub fn all(proxy: &str, no_proxy: &str) -> Self {
        Self(Arc::new(Matcher::builder().all(proxy).no(no_proxy).build()))
    }
}

/// How long a tunnel has to open, with the target's name resolved. Less than [`DEADLINE`], so that
/// a proxy that is late is known as the reason.
const TUNNEL: Duration = Duration::from_secs(4);

/// The proxy did not open a tunnel, which says nothing about the target.
#[derive(Debug)]
pub(crate) struct ProxyFailure(io::Error);

impl ProxyFailure {
    fn error(error: io::Error) -> io::Error {
        io::Error::other(Self(error))
    }
}

impl std::fmt::Display for ProxyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ProxyFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

/// How a name is turned into addresses.
pub type Resolver = Arc<
    dyn Fn(String, u16) -> Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send>>
        + Send
        + Sync,
>;

fn system_resolver() -> Resolver {
    Arc::new(|host, port| {
        Box::pin(async move { Ok(tokio::net::lookup_host((host, port)).await?.collect()) })
    })
}

/// The connector: where `reach` allows, through the proxy the destination calls for, with TLS
/// for `https`.
#[derive(Clone)]
pub struct Connector {
    reach: Reach,
    tls: tokio_rustls::TlsConnector,
    proxies: Proxies,
    resolve: Resolver,
    /// Where a site is served, by address or name. When given, `Reach::Public` allows a private
    /// address only when it is one of these.
    served: Option<Arc<[String]>>,
    /// How long a failed connection to an address that is not public takes. When given, all of
    /// them fail with [`UNREAD`] after this time.
    alike: Option<Duration>,
}

/// How long each failed connection of [`Connector::alike`] takes. This is less than [`DEADLINE`],
/// so that the caller's own limit does not answer first.
pub(crate) const ALIKE: Duration = Duration::from_secs(4);

/// What a failed connection of [`Connector::alike`] says.
pub(crate) const UNREAD: &str =
    "Zeabur could not read from this address. The reason is in the log of Zeabur's server.";

/// A connector that connects where `reach` allows, trusts what `tls` trusts, and uses the proxy
/// the environment names.
#[must_use]
pub fn connector(reach: Reach, tls: &Arc<rustls::ClientConfig>) -> Connector {
    connector_with(reach, tls, Proxies::from_env())
}

/// [`connector`] with the proxies given instead of the environment's.
#[must_use]
pub fn connector_with(
    reach: Reach,
    tls: &Arc<rustls::ClientConfig>,
    proxies: Proxies,
) -> Connector {
    Connector {
        reach,
        tls: tokio_rustls::TlsConnector::from(Arc::clone(tls)),
        proxies,
        resolve: system_resolver(),
        served: None,
        alike: None,
    }
}

impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connector")
            .field("reach", &self.reach)
            .finish_non_exhaustive()
    }
}

impl Connector {
    pub(crate) fn resolving(mut self, resolve: Resolver) -> Self {
        self.resolve = resolve;
        self
    }

    /// Allows a private address only when `served` names it, by itself or by a name that resolves
    /// to it now.
    pub(crate) fn served_on(mut self, served: Vec<String>) -> Self {
        self.served = Some(served.into());
        self
    }

    /// Makes every failed connection to an address that is not public look the same: it says
    /// [`UNREAD`] after `time`, and the reason goes to the log. For hosts that a person types.
    pub(crate) const fn alike(mut self, time: Duration) -> Self {
        self.alike = Some(time);
        self
    }

    /// Where the connection to `host` goes: no proxy for a local address or a host `NO_PROXY`
    /// covers.
    pub(crate) fn route(&self, host: &str, uri: &Uri) -> Option<Intercept> {
        if is_local(host) {
            return None;
        }
        self.proxies.0.intercept(uri)
    }

    /// The addresses of `host` that may be connected to, in the order the resolver gave them.
    pub(crate) async fn targets(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            let address = SocketAddr::new(ip, port);
            if self.checked(vec![address]).await.is_empty() {
                return Err(refused(format!("Zeabur does not connect to {ip}")));
            }
            return Ok(vec![address]);
        }
        let found = (self.resolve)(host.to_owned(), port).await?;
        let addresses = self.checked(found).await;
        if addresses.is_empty() {
            return Err(refused(format!(
                "Zeabur does not connect to the addresses of {host}"
            )));
        }
        Ok(addresses)
    }

    /// Those of `addresses` that `reach` allows, without the private ones where a site is not
    /// served.
    async fn checked(&self, mut addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
        addresses.retain(|a| allowed(self.reach, a.ip()));
        let Some(served) = self.served.as_deref() else {
            return addresses;
        };
        if self.reach == Reach::Public && addresses.iter().any(|a| private(a.ip())) {
            let served = self.addresses_of(served).await;
            addresses.retain(|a| !private(a.ip()) || served.contains(&counted(a.ip())));
        }
        addresses
    }

    /// The addresses that `served` names. A name that does not resolve adds none.
    async fn addresses_of(&self, served: &[String]) -> Vec<IpAddr> {
        let mut found = Vec::new();
        for name in served {
            if let Ok(ip) = name.parse::<IpAddr>() {
                found.push(counted(ip));
            } else if let Ok(addresses) = (self.resolve)(name.clone(), 0).await {
                found.extend(addresses.iter().map(|a| counted(a.ip())));
            }
        }
        found
    }

    async fn connect(&self, uri: Uri) -> io::Result<Conn> {
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(io::Error::other("only http and https URLs are supported")),
        };
        let host = uri
            .host()
            .map(|h| h.trim_start_matches('[').trim_end_matches(']').to_owned())
            .ok_or_else(|| io::Error::other("the URL has no host"))?;
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let Some(time) = self.alike else {
            return self.open_to(&uri, https, host, port).await;
        };
        let targets = self.targets(&host, port).await?;
        let public = targets.iter().all(|a| is_public(a.ip()));
        // The name is resolved once, so the addresses looked at here are the ones connected to.
        let this = self.clone().resolved(host.clone(), targets);
        if public {
            return this.open_to(&uri, https, host, port).await;
        }
        let end = Instant::now() + time;
        let opened = tokio::time::timeout_at(end, this.open_to(&uri, https, host.clone(), port));
        let reason = match opened.await {
            Ok(Ok(connection)) => return Ok(connection),
            Ok(Err(error)) => describe(&error),
            Err(_elapsed) => "no answer in time".to_owned(),
        };
        tracing::info!(%host, port, %reason, "could not connect to a host that a person named");
        tokio::time::sleep_until(end).await;
        Err(io::Error::other(UNREAD))
    }

    /// Answers `host` with `addresses`, and asks the resolver for any other name, such as the
    /// proxy's.
    fn resolved(mut self, host: String, addresses: Vec<SocketAddr>) -> Self {
        let other = Arc::clone(&self.resolve);
        self.resolve = Arc::new(move |name, port| {
            if name == host {
                let addresses = addresses.clone();
                Box::pin(async move { Ok(addresses) })
            } else {
                other(name, port)
            }
        });
        self
    }

    /// The connection to `host`, with TLS for `https`.
    async fn open_to(&self, uri: &Uri, https: bool, host: String, port: u16) -> io::Result<Conn> {
        let tcp = match self.route(&host, uri) {
            None => self.dial(&host, port).await?,
            Some(proxy) => self.tunnel(&proxy, &host, port).await?,
        };
        if !https {
            return Ok(Conn::new(tcp));
        }
        let name = ServerName::try_from(host).map_err(io::Error::other)?;
        Ok(Conn::new(self.tls.connect(name, tcp).await?))
    }

    /// A direct connection to the first checked address that answers.
    async fn dial(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        first(self.targets(host, port).await?).await
    }

    /// A `CONNECT` tunnel through `proxy`. The proxy hop is not checked, since an administrator
    /// chose it. For [`Reach::Public`] the tunnel is asked for the checked address of the target
    /// and not for its name, so the proxy cannot resolve the name to somewhere else.
    ///
    /// # Errors
    ///
    /// A [`ProxyFailure`], or why the target has no address to ask for.
    async fn tunnel(&self, proxy: &Intercept, host: &str, port: u16) -> io::Result<TcpStream> {
        let start = Instant::now();
        let authorities: Vec<String> = match self.reach {
            Reach::Public => self
                .targets(host, port)
                .await?
                .iter()
                .map(ToString::to_string)
                .collect(),
            Reach::Any => vec![host.parse::<IpAddr>().map_or_else(
                |_| format!("{host}:{port}"),
                |ip| SocketAddr::new(ip, port).to_string(),
            )],
        };
        self.open(proxy, &authorities, start + TUNNEL)
            .await
            .map_err(ProxyFailure::error)
    }

    /// A tunnel through `proxy` to the first of `authorities` that it reaches before `end`.
    async fn open(
        &self,
        proxy: &Intercept,
        authorities: &[String],
        end: Instant,
    ) -> io::Result<TcpStream> {
        let uri = proxy.uri();
        if uri.scheme_str() != Some("http") {
            return Err(io::Error::other(
                "only an http:// proxy is supported, which tunnels with CONNECT",
            ));
        }
        let proxy_host = uri
            .host()
            .map(|h| h.trim_start_matches('[').trim_end_matches(']'))
            .ok_or_else(|| io::Error::other("the proxy URL has no host"))?;
        let proxy_port = uri.port_u16().unwrap_or(80);
        let hop = if let Ok(ip) = proxy_host.parse::<IpAddr>() {
            vec![SocketAddr::new(ip, proxy_port)]
        } else {
            let found = (self.resolve)(proxy_host.to_owned(), proxy_port);
            tokio::time::timeout_at(end, found)
                .await
                .map_err(|_elapsed| late(format!("{proxy_host} did not resolve in time")))??
        };
        // Each checked address gets its share of the time, so one the proxy cannot reach does not
        // use it all.
        let share = end.saturating_duration_since(Instant::now())
            / u32::try_from(authorities.len().max(1)).unwrap_or(1);
        let mut last = None;
        for authority in authorities {
            let attempt = tokio::time::timeout(share, open_tunnel(proxy, &hop, authority)).await;
            match attempt {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(error)) => last = Some(error),
                Err(_elapsed) => {
                    last = Some(late(format!(
                        "the proxy did not open a tunnel to {authority} in time"
                    )));
                }
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other("no address to tunnel to")))
    }
}

/// One `CONNECT` to `authority` through the proxy at `hop`.
async fn open_tunnel(
    proxy: &Intercept,
    hop: &[SocketAddr],
    authority: &str,
) -> io::Result<TcpStream> {
    let mut stream = first(hop.to_vec()).await?;
    let mut head = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(authorization) = proxy.basic_auth().and_then(|v| v.to_str().ok()) {
        head.push_str("Proxy-Authorization: ");
        head.push_str(authorization);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    let status = read_status(&mut stream).await?;
    if !(200..300).contains(&status) {
        return Err(io::Error::other(format!(
            "the proxy refused the tunnel to {authority} with status {status}"
        )));
    }
    Ok(stream)
}

/// The status of a proxy's answer to `CONNECT`. The head is read byte by byte, so nothing the
/// target sends after it is taken.
async fn read_status(stream: &mut TcpStream) -> io::Result<u16> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= PROXY_HEAD_LIMIT {
            return Err(io::Error::other("the proxy's answer is too long"));
        }
        head.push(stream.read_u8().await?);
    }
    String::from_utf8_lossy(&head)
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| io::Error::other("the proxy did not answer with an HTTP status"))
}

/// The first connection to succeed. The next address is tried when the one before it fails or
/// has not answered within [`STAGGER`], and the earlier attempts keep going, so an address that
/// silently drops packets does not hold up the others.
async fn first(addresses: Vec<SocketAddr>) -> io::Result<TcpStream> {
    let mut remaining = addresses.into_iter();
    let mut attempts = JoinSet::new();
    let mut last = None;
    loop {
        if let Some(address) = remaining.next() {
            attempts.spawn(TcpStream::connect(address));
        } else if attempts.is_empty() {
            break;
        }
        let Ok(finished) = tokio::time::timeout(STAGGER, attempts.join_next()).await else {
            continue;
        };
        match finished {
            Some(Ok(Ok(stream))) => return Ok(stream),
            Some(Ok(Err(error))) => last = Some(error),
            Some(Err(error)) => last = Some(io::Error::other(error)),
            None => {}
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no address to connect to")))
}

fn late(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, message)
}

fn refused(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// Whether `ip` is an address on the public internet, as far as Zeabur tells them apart.
const fn is_public(ip: IpAddr) -> bool {
    allowed(Reach::Public, ip) && !private(ip)
}

/// Whether `host` names this machine or its link: a name under `localhost`, or a loopback,
/// unspecified or link-local address. Such a destination is never sent to a proxy.
pub(crate) fn is_local(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    let Ok(ip) = host.parse::<IpAddr>() else {
        return false;
    };
    match counted(ip) {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_unicast_link_local(),
    }
}

impl tower::Service<Uri> for Connector {
    type Response = Conn;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Conn>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let this = self.clone();
        Box::pin(async move {
            tokio::time::timeout(DEADLINE, this.connect(uri))
                .await
                .map_err(|_elapsed| {
                    io::Error::new(io::ErrorKind::TimedOut, "connecting timed out")
                })?
        })
    }
}

trait Io: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// An open connection, in TLS or not.
pub struct Conn(TokioIo<Box<dyn Io>>);

impl Conn {
    fn new(io: impl AsyncRead + AsyncWrite + Send + Unpin + 'static) -> Self {
        Self(TokioIo::new(Box::new(io)))
    }
}

impl Read for Conn {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl Write for Conn {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl Connection for Conn {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn").finish_non_exhaustive()
    }
}
