//! Object stores' S3 gateways, through the S3 service of Apache `OpenDAL` [opendal-s3]. The server
//! signs each request with the store's key, so the key never reaches the page.
//!
//! `OpenDAL` sends its requests through `Transport`, the pooled client of `zeabur_http`: the
//! reach rules and TLS trust are the same as for every other request Zeabur sends. The store's key
//! is the operator's only credential; `OpenDAL` reads no environment variable, file or instance
//! metadata. Requests use path-style addresses (`<gateway>/<bucket>/<key>`) [s3-paths].
//!
//! `OpenDAL` reads a whole answer into memory, except the body of an object it reads. So every
//! other answer stops at [`MAX_ANSWER`] bytes.
//!
//! [opendal-s3]: https://docs.rs/opendal/0.59.5/opendal/services/struct.S3.html
//! [s3-paths]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/VirtualHosting.html#path-style-access

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Request, Response};
use futures_util::StreamExt as _;
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt as _;
use hyper_util::client::legacy::Client;
use opendal::raw::Operation;
use opendal::{
    Buffer, ErrorKind, HttpBody, HttpTransport, HttpTransporter, OperationContext, Operator,
    services,
};
use reqsign_aws_v4::StaticCredentialProvider;
use reqsign_core::ProvideCredentialChain;
use zeabur_http::{self, Connector, IDLE, Tls, connector, describe, pooled, refuse_named};

/// How long the gateway may take to start answering once the request is sent.
pub(crate) const FIRST_BYTE: Duration = Duration::from_secs(30);
/// How long the gateway may stop taking a request's bytes, or stop sending an answer's bytes.
pub(crate) const QUIET: Duration = Duration::from_secs(30);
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

/// The client for stores' gateways.
#[derive(Clone)]
pub struct Gateways {
    transport: Result<HttpTransporter, String>,
    endpoint: Option<String>,
}

impl std::fmt::Debug for Gateways {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateways")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl Gateways {
    /// A client that connects where `reach` allows and trusts what `tls` trusts; `endpoint`, when
    /// given, is where every store's gateway is reached instead of its Service (for tests).
    #[must_use]
    pub fn new(reach: zeabur_http::Reach, tls: &Tls, endpoint: Option<String>) -> Self {
        let transport = tls
            .as_ref()
            .map(|tls| {
                HttpTransporter::new(Transport {
                    client: pooled(connector(reach, tls), IDLE),
                    reach,
                })
            })
            .map_err(Clone::clone);
        Self {
            transport,
            endpoint,
        }
    }

    /// The address of the gateway at `host:port`.
    pub(crate) fn endpoint(&self, host: &str, port: u16) -> String {
        self.endpoint
            .clone()
            .unwrap_or_else(|| format!("http://{host}:{port}"))
    }

    /// An operator on `bucket` at the gateway `endpoint`, signed with `keys` only.
    pub(crate) fn operator(
        &self,
        endpoint: &str,
        bucket: &str,
        keys: &Keys,
    ) -> Result<Operator, String> {
        let transport = self.transport.clone()?;
        let only_the_store_key = ProvideCredentialChain::new()
            .push(StaticCredentialProvider::new(&keys.id, &keys.secret));
        let builder = services::S3::default()
            .endpoint(endpoint)
            .bucket(bucket)
            .region(REGION)
            .disable_config_load()
            .disable_ec2_metadata()
            .credential_provider_chain(only_the_store_key);
        let operator = Operator::new(builder).map_err(|e| e.to_string())?;
        Ok(operator.with_context(OperationContext::new().with_http_transport(transport)))
    }
}

/// Why a request got no complete answer from the gateway: the source of the `OpenDAL` error.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unanswered {
    /// The request was refused before it was sent, could not be sent, or got no answer in time.
    #[error("{0}")]
    Unreached(String),
    /// The answer stopped before its end.
    #[error("{0}")]
    BrokeOff(String),
    /// The answer was longer than [`MAX_ANSWER`] bytes.
    #[error("the answer was longer than {MAX_ANSWER} bytes")]
    TooLong,
}

impl Unanswered {
    /// Why `error` got no complete answer; `None` when the gateway answered.
    pub(crate) fn of(error: &opendal::Error) -> Option<&Self> {
        std::error::Error::source(error).and_then(|source| source.downcast_ref())
    }

    fn into_error(self) -> opendal::Error {
        opendal::Error::new(ErrorKind::Unexpected, self.to_string()).set_source(self)
    }
}

/// The gateway's error code and message [s3-errors], which name no key.
///
/// [s3-errors]: https://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    pub(crate) code: String,
    pub(crate) message: String,
}

impl Said {
    /// What the gateway said in `error`. `OpenDAL` 0.59 puts S3's error in the message as
    /// `S3Error { code: "…", message: "…", … }`; a message of another form is the message.
    pub(crate) fn of(error: &opendal::Error) -> Self {
        let text = error.message();
        let field = |name: &str| {
            text.split_once(&format!("{name}: \""))
                .map(|(_, rest)| debug_string(rest))
        };
        match (
            text.starts_with("S3Error {"),
            field("code"),
            field("message"),
        ) {
            (true, Some(code), Some(message)) => Self { code, message },
            _ => Self {
                code: String::new(),
                message: text.to_owned(),
            },
        }
    }
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.code, self.message)
    }
}

/// The text of a string as `Debug` writes it, from after its opening quote to its closing one.
fn debug_string(rest: &str) -> String {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    out
}

/// `OpenDAL`'s HTTP transport over the pooled client of `zeabur_http`. Another transport, such as
/// a port-forward through kube-apiserver, can take its place in [`Gateways::new`].
struct Transport {
    client: Client<Connector, Body>,
    reach: zeabur_http::Reach,
}

impl HttpTransport for Transport {
    async fn fetch(&self, request: Request<Buffer>) -> opendal::Result<Response<HttpBody>> {
        let (parts, buffer) = request.into_parts();
        let object_read = parts.extensions.get::<Operation>() == Some(&Operation::Read);
        refuse_named(self.reach, &parts.uri).map_err(|e| Unanswered::Unreached(e).into_error())?;
        let (body, sent) = Sending::new(buffer);
        let answer = self
            .client
            .request(Request::from_parts(parts, Body::new(body)));
        let answer = tokio::select! {
            answer = answer => answer
                .map_err(|e| Unanswered::Unreached(describe(&e)).into_error())?,
            why = late(sent) => return Err(Unanswered::Unreached(why.to_owned()).into_error()),
        };
        let (parts, body) = answer.into_parts();
        // An object's bytes stream to the client; `OpenDAL` reads any other answer whole.
        let limit = (!(object_read && parts.status.is_success())).then_some(MAX_ANSWER);
        // hyper fails a body shorter than its `Content-Length`, and a `HEAD` answer has none.
        Ok(Response::from_parts(
            parts,
            HttpBody::new(Answer::new(body, limit), None),
        ))
    }
}

/// Ends when the gateway stops taking the body that `sent` follows for [`QUIET`], or does not
/// answer within [`FIRST_BYTE`] of its last byte, and says which. The gateway answers an upload
/// only after its last byte.
async fn late(mut sent: tokio::sync::watch::Receiver<bool>) -> &'static str {
    while !*sent.borrow_and_update() {
        match tokio::time::timeout(QUIET, sent.changed()).await {
            Err(_quiet) => return "the gateway stopped taking the request's bytes",
            Ok(Err(_dropped)) => break,
            Ok(Ok(())) => {}
        }
    }
    tokio::time::sleep(FIRST_BYTE).await;
    "the gateway did not answer in time"
}

/// An answer's bytes, which stop after `limit` bytes or when the gateway is quiet for [`QUIET`].
struct Answer<B> {
    body: http_body_util::BodyDataStream<B>,
    quiet: Pin<Box<tokio::time::Sleep>>,
    read: usize,
    limit: Option<usize>,
}

impl<B: http_body::Body> Answer<B> {
    fn new(body: B, limit: Option<usize>) -> Self {
        Self {
            body: body.into_data_stream(),
            quiet: Box::pin(tokio::time::sleep(QUIET)),
            read: 0,
            limit,
        }
    }
}

impl<B> futures_util::Stream for Answer<B>
where
    B: http_body::Body<Data = Bytes> + Unpin,
    B::Error: std::error::Error + 'static,
{
    type Item = opendal::Result<Buffer>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let chunk = match this.body.poll_next_unpin(cx) {
            Poll::Ready(Some(Ok(chunk))) => chunk,
            Poll::Ready(Some(Err(e))) => {
                return Poll::Ready(Some(Err(Unanswered::BrokeOff(describe(&e)).into_error())));
            }
            Poll::Ready(None) => return Poll::Ready(None),
            Poll::Pending => {
                return this.quiet.as_mut().poll(cx).map(|()| {
                    let quiet = "the gateway stopped sending the answer".to_owned();
                    Some(Err(Unanswered::BrokeOff(quiet).into_error()))
                });
            }
        };
        this.quiet
            .as_mut()
            .reset(tokio::time::Instant::now() + QUIET);
        this.read = this.read.saturating_add(chunk.len());
        if this.limit.is_some_and(|limit| this.read > limit) {
            return Poll::Ready(Some(Err(Unanswered::TooLong.into_error())));
        }
        Poll::Ready(Some(Ok(Buffer::from(chunk))))
    }
}

/// A request's body from `OpenDAL`'s buffer, in frames of up to [`FRAME`] bytes. It signals each
/// frame handed over, with `true` once the last one is.
struct Sending {
    buffer: Buffer,
    frame: Bytes,
    sent: tokio::sync::watch::Sender<bool>,
}

impl Sending {
    fn new(buffer: Buffer) -> (Self, tokio::sync::watch::Receiver<bool>) {
        let (sent, progress) = tokio::sync::watch::channel(buffer.is_empty());
        let body = Self {
            buffer,
            frame: Bytes::new(),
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
            match Iterator::next(&mut this.buffer) {
                Some(bytes) => this.frame = bytes,
                None => break,
            }
        }
        let next =
            (!this.frame.is_empty()).then(|| this.frame.split_to(this.frame.len().min(FRAME)));
        this.sent.send_replace(http_body::Body::is_end_stream(this));
        Poll::Ready(next.map(|bytes| Ok(Frame::data(bytes))))
    }

    fn is_end_stream(&self) -> bool {
        self.frame.is_empty() && self.buffer.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        let left = self.frame.len().saturating_add(self.buffer.len());
        SizeHint::with_exact(u64::try_from(left).unwrap_or(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_gateway_said_from_the_error() {
        let error = opendal::Error::new(
            ErrorKind::NotFound,
            r#"S3Error { code: "NoSuchKey", message: "a \"b\" c", resource: "", request_id: "" }"#,
        );
        assert_eq!(
            Said::of(&error),
            Said {
                code: "NoSuchKey".to_owned(),
                message: "a \"b\" c".to_owned()
            }
        );
        let plain = opendal::Error::new(ErrorKind::Unexpected, "<html>busy</html>");
        assert_eq!(Said::of(&plain).message, "<html>busy</html>");
    }

    #[test]
    fn knows_an_answer_that_broke_off() {
        let error = Unanswered::BrokeOff("reset".to_owned()).into_error();
        assert!(matches!(
            Unanswered::of(&error),
            Some(Unanswered::BrokeOff(e)) if e == "reset"
        ));
        assert!(Unanswered::of(&opendal::Error::new(ErrorKind::NotFound, "")).is_none());
    }

    #[tokio::test]
    async fn a_body_signals_each_frame_and_its_end() {
        let big = Bytes::from(vec![7_u8; FRAME + 1]);
        let buffer = Buffer::from(vec![big, Bytes::from_static(b"c")]);
        let (mut body, sent) = Sending::new(buffer);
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
        let (_empty, sent) = Sending::new(Buffer::new());
        assert!(*sent.borrow());
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_the_gateway_stops_taking_is_late() {
        let (mut body, sent) = Sending::new(Buffer::from(vec![7_u8; 2 * FRAME]));
        let start = tokio::time::Instant::now();
        let waiting = tokio::spawn(late(sent));
        tokio::time::sleep(QUIET / 2).await;
        let _first = body.frame().await;
        assert_eq!(
            waiting.await.unwrap(),
            "the gateway stopped taking the request's bytes"
        );
        assert_eq!(start.elapsed(), QUIET / 2 + QUIET);

        let (_empty, sent) = Sending::new(Buffer::new());
        let start = tokio::time::Instant::now();
        assert_eq!(late(sent).await, "the gateway did not answer in time");
        assert_eq!(start.elapsed(), FIRST_BYTE);
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_that_goes_quiet_broke_off() {
        let frames = futures_util::stream::iter([Ok::<_, Infallible>(Frame::data(
            Bytes::from_static(b"ab"),
        ))])
        .chain(futures_util::stream::pending());
        let mut answer = Answer::new(http_body_util::StreamBody::new(frames), Some(MAX_ANSWER));
        let first = answer.next().await.unwrap().unwrap();
        assert_eq!(first.to_bytes(), Bytes::from_static(b"ab"));
        let quiet = answer.next().await.unwrap().unwrap_err();
        assert!(matches!(
            Unanswered::of(&quiet),
            Some(Unanswered::BrokeOff(_))
        ));
    }
}
