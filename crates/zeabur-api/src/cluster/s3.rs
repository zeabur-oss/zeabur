//! Object stores' S3 gateways.
//!
//! rusty-s3 [rusty-s3] signs each request with the store's key. The key never reaches the page.
//! In the cluster ([`Route::Direct`]) the pooled client of `zeabur_http` sends it, so the reach
//! rules and TLS trust are the same as for every other request Zeabur sends. On the person's
//! computer ([`Route::PortForward`]) each connection is a port-forward to a ready pod of the
//! gateway's Service, as the person. The request still names the Service's address, which is
//! what the gateway receives and what the signature covers.
//!
//! rusty-s3 only builds and signs requests and parses answers; it sends nothing and reads no
//! environment variable, file or instance metadata. The signature is in the query string
//! [s3-presign], and requests use path-style addresses (`<gateway>/<bucket>/<key>`) [s3-paths].
//!
//! An object's bytes stream; every other answer stops at [`MAX_ANSWER`] bytes.
//!
//! [rusty-s3]: https://docs.rs/rusty-s3/0.12.0/rusty_s3/
//! [s3-presign]: https://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-query-string-auth.html
//! [s3-paths]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/VirtualHosting.html#path-style-access

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, Response, StatusCode, Uri};
use futures_util::{StreamExt as _, TryStreamExt as _};
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt as _;
use hyper::body::Incoming;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo};
use instant_xml::FromXml;
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use zeabur_http::{self, Connector, IDLE, Tls, connector, describe, pooled, refuse_named};
use zeabur_kube::forward::PodPort;
use zeabur_kube::{Cluster, ClusterError};

/// How long the gateway may take to start answering once the request is sent.
pub(crate) const FIRST_BYTE: Duration = Duration::from_secs(30);
/// How long the gateway may stop taking a request's bytes, or stop sending an answer's bytes.
pub(crate) const QUIET: Duration = Duration::from_secs(30);
/// How long a signature holds; the gateway checks it when a request starts.
const SIGNED_FOR: Duration = Duration::from_mins(5);
/// The most bytes of a request's body handed over at once, so a write that stalls shows soon.
const FRAME: usize = 64 * 1024;
/// The most bytes of an answer Zeabur reads, except an object's bytes.
///
/// A full listing page holds 1000 keys of up to 1024 bytes, which escaping (`&` to `&amp;`) can
/// make five times longer, plus about 500 bytes of size, time, tag and class each: under 6 MiB.
pub const MAX_ANSWER: usize = 8 * 1024 * 1024;
/// The region in the signature's scope. A `SeaweedFS` gateway takes any; `us-east-1` is S3's
/// default.
const REGION: &str = "us-east-1";

/// A store's access key.
#[derive(Clone)]
pub(crate) struct Keys {
    /// The access key ID.
    pub(crate) id: String,
    /// The secret access key.
    pub(crate) secret: String,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys").finish_non_exhaustive()
    }
}

/// How Zeabur connects to a store's gateway.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Route {
    /// To its Service's address, which resolves where Zeabur runs in the cluster.
    #[default]
    Direct,
    /// Through a port-forward to a ready pod of its Service, as the person: Zeabur runs on the
    /// person's computer (Zeabur Desktop, `zeaburctl ui`), where the Service's address does not
    /// resolve.
    PortForward,
}

/// The client for stores' gateways.
#[derive(Clone)]
pub struct Gateways {
    client: Result<Client<Connector, Body>, String>,
    reach: zeabur_http::Reach,
    endpoint: Option<String>,
    route: Route,
}

impl std::fmt::Debug for Gateways {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateways")
            .field("endpoint", &self.endpoint)
            .field("route", &self.route)
            .finish_non_exhaustive()
    }
}

impl Gateways {
    /// A client that connects by `route`, where `reach` allows, and trusts what `tls` trusts;
    /// `endpoint`, when given, is where every store's gateway is reached instead of its Service
    /// (for tests).
    #[must_use]
    pub fn new(
        reach: zeabur_http::Reach,
        tls: &Tls,
        endpoint: Option<String>,
        route: Route,
    ) -> Self {
        let client = tls
            .as_ref()
            .map(|tls| pooled(connector(reach, tls), IDLE))
            .map_err(Clone::clone);
        Self {
            client,
            reach,
            endpoint,
            route,
        }
    }

    /// How a store's gateway is connected to.
    pub(crate) const fn route(&self) -> Route {
        self.route
    }

    /// The address of the gateway at `host:port`.
    pub(crate) fn endpoint(&self, host: &str, port: u16) -> String {
        self.endpoint
            .clone()
            .unwrap_or_else(|| format!("http://{host}:{port}"))
    }

    /// `bucket` at the gateway `endpoint`, signed with `keys` only. With `forward`, each
    /// connection is a port-forward to its pod as its person.
    pub(crate) fn bucket(
        &self,
        endpoint: &str,
        bucket: &str,
        keys: Keys,
        forward: Option<Forward>,
    ) -> Result<Gateway, String> {
        let client = match forward {
            None => Via::Pooled(self.client.clone()?, self.reach),
            Some(forward) => Via::Forward(Client::builder(TokioExecutor::new()).build(forward)),
        };
        let endpoint = endpoint.parse().map_err(|e| format!("{endpoint}: {e}"))?;
        let bucket = Bucket::new(endpoint, UrlStyle::Path, bucket.to_owned(), REGION)
            .map_err(|e| e.to_string())?;
        Ok(Gateway {
            client,
            bucket,
            keys: Credentials::new(keys.id, keys.secret),
        })
    }
}

/// How a gateway's requests are sent.
#[derive(Clone)]
enum Via {
    /// The pooled client of `zeabur_http`, which connects where `reach` allows.
    Pooled(Client<Connector, Body>, zeabur_http::Reach),
    /// A client whose every connection is a [`Forward`].
    Forward(Client<Forward, Body>),
}

impl Via {
    /// Refused when the pooled client may not connect to `uri`.
    fn refuse(&self, uri: &Uri) -> Result<(), String> {
        match self {
            Self::Pooled(_, reach) => refuse_named(*reach, uri),
            Self::Forward(_) => Ok(()),
        }
    }

    async fn request(
        &self,
        request: Request<Body>,
    ) -> Result<Response<Incoming>, hyper_util::client::legacy::Error> {
        match self {
            Self::Pooled(client, _) => client.request(request).await,
            Self::Forward(client) => client.request(request).await,
        }
    }
}

/// Opens each connection to a gateway as a port-forward to `target`, as the person of `cluster`.
#[derive(Clone)]
pub(crate) struct Forward {
    pub(crate) cluster: Arc<dyn Cluster>,
    pub(crate) target: PodPort,
}

impl tower::Service<Uri> for Forward {
    type Response = TokioIo<Forwarded>;
    type Error = ClusterError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, ClusterError>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), ClusterError>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _uri: Uri) -> Self::Future {
        let Self { cluster, target } = self.clone();
        Box::pin(async move {
            let stream = cluster
                .port_forward(&target.namespace, &target.pod, target.port)
                .await?;
            Ok(TokioIo::new(Forwarded(stream)))
        })
    }
}

/// A port-forward's stream, as a connection of the HTTP client.
pub(crate) struct Forwarded(tokio::io::DuplexStream);

impl Connection for Forwarded {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl tokio::io::AsyncRead for Forwarded {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Forwarded {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().0).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_shutdown(cx)
    }
}

/// One bucket at a gateway, and the key that signs its requests.
#[derive(Clone)]
pub(crate) struct Gateway {
    client: Via,
    pub(crate) bucket: Bucket,
    pub(crate) keys: Credentials,
}

/// A signed request: its method, address and the headers in its signature.
#[derive(Debug)]
pub(crate) struct Signed {
    method: rusty_s3::Method,
    url: url::Url,
    headers: Vec<(String, String)>,
    first_byte: Duration,
}

impl Signed {
    /// Signs `action`. Its headers must be sent as they are; [`Signed::header`] adds others.
    pub(crate) fn new<'a, A: S3Action<'a>>(mut action: A) -> Self {
        let headers = action
            .headers_mut()
            .iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        Self {
            method: A::METHOD,
            url: action.sign(SIGNED_FOR),
            headers,
            first_byte: FIRST_BYTE,
        }
    }

    /// Lets the gateway take up to `wait` to start answering, instead of [`FIRST_BYTE`].
    pub(crate) const fn wait(mut self, wait: Duration) -> Self {
        self.first_byte = wait;
        self
    }

    /// Adds the header `name` outside the signature.
    pub(crate) fn header(mut self, name: &str, value: String) -> Self {
        self.headers.push((name.to_owned(), value));
        self
    }
}

impl Gateway {
    /// Sends `signed` with `body`. An answer with an error status is [`Failed::Refused`]; any other
    /// answer's bytes stream.
    pub(crate) async fn send(
        &self,
        signed: Signed,
        body: Vec<Bytes>,
    ) -> Result<Response<Answer<Incoming>>, Failed> {
        let uri: Uri = signed
            .url
            .as_str()
            .parse()
            .map_err(|e: axum::http::uri::InvalidUri| Failed::Unreached(e.to_string()))?;
        self.client.refuse(&uri).map_err(Failed::Unreached)?;
        let mut request = Request::builder().method(signed.method.to_str()).uri(uri);
        for (name, value) in signed.headers {
            request = request.header(name, value);
        }
        let (body, sent) = Sending::new(body);
        let request = request
            .body(Body::new(body))
            .map_err(|e| Failed::Unreached(e.to_string()))?;
        let answer = tokio::select! {
            answer = self.client.request(request) => answer
                .map_err(|e| Failed::Unreached(describe(&e)))?,
            why = late(sent, signed.first_byte) => return Err(Failed::Unreached(why.to_owned())),
        };
        let (parts, body) = answer.into_parts();
        let answer = Answer::new(body);
        if !parts.status.is_success() {
            let text = answer.whole().await?;
            return Err(Failed::Refused {
                status: parts.status,
                said: Said::of(&text),
            });
        }
        Ok(Response::from_parts(parts, answer))
    }

    /// Sends `signed` with `body` and reads the whole answer.
    pub(crate) async fn read(
        &self,
        signed: Signed,
        body: Vec<Bytes>,
    ) -> Result<(HeaderMap, Bytes), Failed> {
        let (parts, answer) = self.send(signed, body).await?.into_parts();
        Ok((parts.headers, answer.whole().await?))
    }

    /// Sends `signed` and reads its answer as S3's XML with `parse`.
    pub(crate) async fn parse<T, E: std::fmt::Display>(
        &self,
        signed: Signed,
        body: Vec<Bytes>,
        parse: impl FnOnce(&str) -> Result<T, E>,
    ) -> Result<T, Failed> {
        let (_, bytes) = self.read(signed, body).await?;
        let text = std::str::from_utf8(&bytes).map_err(|e| Failed::Garbled(e.to_string()))?;
        parse(text).map_err(|e| Failed::Garbled(e.to_string()))
    }
}

/// Why a request to the gateway failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Failed {
    /// The request was refused before it was sent, could not be sent, or got no answer in time.
    #[error("{0}")]
    Unreached(String),
    /// The answer stopped before its end.
    #[error("{0}")]
    BrokeOff(String),
    /// The answer was longer than [`MAX_ANSWER`] bytes.
    #[error("the answer was longer than {MAX_ANSWER} bytes")]
    TooLong,
    /// The gateway may have assembled the parts.
    #[error("unknown result for upload {0}")]
    UploadUnknown(String),
    /// The gateway refused the request.
    #[error("{said}")]
    Refused { status: StatusCode, said: Said },
    /// The answer is not one S3 sends.
    #[error("{0}")]
    Garbled(String),
}

/// The gateway's error code and message [s3-errors], which name no key.
///
/// [s3-errors]: https://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    pub(crate) code: String,
    pub(crate) message: String,
}

/// A 200 response can carry an S3 error.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteResult {
    Copied,
    Completed,
    Error(Said),
}

const S3: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

// FromXml needs the root name and namespace at compile time.
macro_rules! success {
    ($text:expr, $name:tt) => {
        success!($text, $name, "") || success!($text, $name, S3)
    };
    ($text:expr, $name:tt, $ns:tt) => {{
        #[derive(FromXml)]
        #[xml(rename = $name, ns($ns))]
        struct Success {
            #[xml(rename = "ETag")]
            etag: String,
            #[xml(rename = "Error")]
            error: Option<String>,
        }
        instant_xml::from_str::<Success>($text)
            .is_ok_and(|r| r.error.is_none() && !r.etag.trim().trim_matches('"').trim().is_empty())
    }};
}

impl WriteResult {
    pub(crate) fn read(body: &[u8]) -> Option<Self> {
        use xmlparser::{ElementEnd, Token, Tokenizer};

        let text = std::str::from_utf8(body).ok()?.trim_ascii();
        // instant-xml stops at the first root. Reject extra elements and trailing text.
        let Token::ElementEnd {
            end: ElementEnd::Close(_, root),
            ..
        } = Tokenizer::from(text).last()?.ok()?
        else {
            return None;
        };
        match root.as_str() {
            "CopyObjectResult" => success!(text, "CopyObjectResult").then_some(Self::Copied),
            "CompleteMultipartUploadResult" => {
                success!(text, "CompleteMultipartUploadResult").then_some(Self::Completed)
            }
            "Error" => Said::in_error(text)
                .filter(|e| !e.code.trim().is_empty())
                .map(Self::Error),
            _ => None,
        }
    }
}

impl Said {
    /// What the gateway said in the answer `body`; a body that is not S3's `<Error>` is the
    /// message.
    pub(crate) fn of(body: &[u8]) -> Self {
        std::str::from_utf8(body)
            .ok()
            .and_then(Self::in_error)
            .unwrap_or_else(|| Self {
                code: String::new(),
                message: String::from_utf8_lossy(body).trim().to_owned(),
            })
    }

    /// What the gateway said, when `text` is S3's `<Error>`.
    fn in_error(text: &str) -> Option<Self> {
        macro_rules! error {
            ($text:expr, $ns:tt) => {{
                #[derive(FromXml)]
                #[xml(rename = "Error", ns($ns), rename_all = "PascalCase")]
                struct ErrorAnswer {
                    code: Option<String>,
                    message: Option<String>,
                }
                instant_xml::from_str::<ErrorAnswer>($text)
                    .ok()
                    .map(|e| Said {
                        code: e.code.unwrap_or_default(),
                        message: e.message.unwrap_or_default(),
                    })
            }};
        }

        let text = text.trim_ascii();
        error!(text, "").or_else(|| error!(text, S3))
    }
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", format!("{} {}", self.code, self.message).trim())
    }
}

/// Ends when the gateway stops taking the body that `sent` follows for [`QUIET`], or does not
/// answer within `first_byte` of its last byte, and says which. The gateway answers an upload
/// only after its last byte.
async fn late(mut sent: tokio::sync::watch::Receiver<bool>, first_byte: Duration) -> &'static str {
    while !*sent.borrow_and_update() {
        match tokio::time::timeout(QUIET, sent.changed()).await {
            Err(_quiet) => return "the gateway stopped taking the request's bytes",
            Ok(Err(_dropped)) => break,
            Ok(Ok(())) => {}
        }
    }
    tokio::time::sleep(first_byte).await;
    "the gateway did not answer in time"
}

/// An answer's bytes, which stop when the gateway is quiet for [`QUIET`].
pub(crate) struct Answer<B> {
    body: http_body_util::BodyDataStream<B>,
    quiet: Pin<Box<tokio::time::Sleep>>,
}

impl<B> Answer<B>
where
    B: http_body::Body<Data = Bytes> + Unpin,
    B::Error: std::error::Error + 'static,
{
    fn new(body: B) -> Self {
        Self {
            body: body.into_data_stream(),
            quiet: Box::pin(tokio::time::sleep(QUIET)),
        }
    }

    /// All the bytes, up to [`MAX_ANSWER`].
    async fn whole(mut self) -> Result<Bytes, Failed> {
        let mut bytes = Vec::new();
        while let Some(chunk) = self.try_next().await? {
            if bytes.len() + chunk.len() > MAX_ANSWER {
                return Err(Failed::TooLong);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes.into())
    }
}

impl<B> futures_util::Stream for Answer<B>
where
    B: http_body::Body<Data = Bytes> + Unpin,
    B::Error: std::error::Error + 'static,
{
    type Item = Result<Bytes, Failed>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let chunk = match this.body.poll_next_unpin(cx) {
            Poll::Ready(Some(Ok(chunk))) => chunk,
            Poll::Ready(Some(Err(e))) => {
                return Poll::Ready(Some(Err(Failed::BrokeOff(describe(&e)))));
            }
            Poll::Ready(None) => return Poll::Ready(None),
            Poll::Pending => {
                return this.quiet.as_mut().poll(cx).map(|()| {
                    let quiet = "the gateway stopped sending the answer".to_owned();
                    Some(Err(Failed::BrokeOff(quiet)))
                });
            }
        };
        this.quiet
            .as_mut()
            .reset(tokio::time::Instant::now() + QUIET);
        Poll::Ready(Some(Ok(chunk)))
    }
}

/// A request's body in frames of up to [`FRAME`] bytes. It signals each frame handed over, with
/// `true` once the last one is.
struct Sending {
    chunks: std::vec::IntoIter<Bytes>,
    frame: Bytes,
    left: usize,
    sent: tokio::sync::watch::Sender<bool>,
}

impl Sending {
    fn new(chunks: Vec<Bytes>) -> (Self, tokio::sync::watch::Receiver<bool>) {
        let left = chunks.iter().map(Bytes::len).sum();
        let (sent, progress) = tokio::sync::watch::channel(left == 0);
        let body = Self {
            chunks: chunks.into_iter(),
            frame: Bytes::new(),
            left,
            sent,
        };
        (body, progress)
    }
}

impl http_body::Body for Sending {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let this = self.get_mut();
        while this.frame.is_empty() {
            match this.chunks.next() {
                Some(bytes) => this.frame = bytes,
                None => break,
            }
        }
        let next =
            (!this.frame.is_empty()).then(|| this.frame.split_to(this.frame.len().min(FRAME)));
        this.left -= next.as_ref().map_or(0, Bytes::len);
        this.sent.send_replace(this.left == 0);
        Poll::Ready(next.map(|bytes| Ok(Frame::data(bytes))))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(u64::try_from(self.left).unwrap_or(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_needs_the_result_of_its_operation_and_an_etag() {
        assert!(matches!(
            WriteResult::read(b"<CopyObjectResult><ETag>x</ETag></CopyObjectResult>"),
            Some(WriteResult::Copied)
        ));
        assert!(matches!(
            WriteResult::read(
                b"<CompleteMultipartUploadResult><ETag>x</ETag></CompleteMultipartUploadResult>"
            ),
            Some(WriteResult::Completed)
        ));
        assert_eq!(
            WriteResult::read(b"<CopyObjectResult><ETag>x</Wrong></CopyObjectResult>"),
            None
        );
    }

    #[test]
    fn reads_what_the_gateway_said_from_its_error() {
        let body = b"<Error><Code>NoSuchKey</Code><Message>a &quot;b&quot; c</Message>\
                     <Resource>/x</Resource><RequestId>1</RequestId></Error>";
        assert_eq!(
            Said::of(body),
            Said {
                code: "NoSuchKey".to_owned(),
                message: "a \"b\" c".to_owned()
            }
        );
        assert_eq!(Said::of(b"<html>busy</html>").message, "<html>busy</html>");
        assert_eq!(
            Said::in_error("<CopyObjectResult></CopyObjectResult>"),
            None
        );
    }

    #[tokio::test]
    async fn a_body_signals_each_frame_and_its_end() {
        let big = Bytes::from(vec![7_u8; FRAME + 1]);
        let (mut body, sent) = Sending::new(vec![big, Bytes::from_static(b"c")]);
        assert_eq!(
            http_body::Body::size_hint(&body).exact(),
            Some(FRAME as u64 + 2)
        );
        assert!(!*sent.borrow());
        let frame = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(frame.len(), FRAME);
        assert!(sent.has_changed().unwrap());
        assert!(!*sent.borrow());
        let rest = body.collect().await.unwrap().to_bytes();
        assert_eq!(&rest[..], &[7, b'c']);
        assert!(*sent.borrow());
        let (_empty, sent) = Sending::new(Vec::new());
        assert!(*sent.borrow());
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_the_gateway_stops_taking_is_late() {
        let (mut body, sent) = Sending::new(vec![Bytes::from(vec![7_u8; 2 * FRAME])]);
        let start = tokio::time::Instant::now();
        let waiting = tokio::spawn(late(sent, FIRST_BYTE));
        tokio::time::sleep(QUIET / 2).await;
        let _first = body.frame().await;
        assert_eq!(
            waiting.await.unwrap(),
            "the gateway stopped taking the request's bytes"
        );
        assert_eq!(start.elapsed(), QUIET / 2 + QUIET);

        let (_empty, sent) = Sending::new(Vec::new());
        let start = tokio::time::Instant::now();
        assert_eq!(
            late(sent, FIRST_BYTE).await,
            "the gateway did not answer in time"
        );
        assert_eq!(start.elapsed(), FIRST_BYTE);
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_that_goes_quiet_broke_off() {
        let frames = futures_util::stream::iter([Ok::<_, Infallible>(Frame::data(
            Bytes::from_static(b"ab"),
        ))])
        .chain(futures_util::stream::pending());
        let mut answer = Answer::new(http_body_util::StreamBody::new(frames));
        let first = answer.next().await.unwrap().unwrap();
        assert_eq!(first, Bytes::from_static(b"ab"));
        let quiet = answer.next().await.unwrap().unwrap_err();
        assert!(matches!(quiet, Failed::BrokeOff(_)));
    }

    #[tokio::test]
    async fn an_answer_longer_than_the_limit_is_too_long() {
        let frames = futures_util::stream::iter([Ok::<_, Infallible>(Frame::data(Bytes::from(
            vec![b'a'; MAX_ANSWER + 1],
        )))]);
        let answer = Answer::new(http_body_util::StreamBody::new(frames));
        assert!(matches!(answer.whole().await, Err(Failed::TooLong)));
    }
}
