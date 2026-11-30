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
        // The gateway answers an upload only after its last byte, so the wait for the answer
        // starts once the body is sent.
        let late = async {
            let _sent_or_dropped = sent.await;
            tokio::time::sleep(FIRST_BYTE).await;
        };
        let answer = tokio::select! {
            answer = answer => answer
                .map_err(|e| Unanswered::Unreached(describe(&e)).into_error())?,
            () = late => {
                return Err(Unanswered::Unreached(
                    "the gateway did not answer in time".to_owned(),
                )
                .into_error());
            }
        };
        let (parts, body) = answer.into_parts();
        // An object's bytes stream to the client; `OpenDAL` reads any other answer whole.
        let limit = (!(object_read && parts.status.is_success())).then_some(MAX_ANSWER);
        let mut read = 0_usize;
        let stream = body.into_data_stream().map(move |chunk| {
            let chunk = chunk.map_err(|e| Unanswered::BrokeOff(describe(&e)).into_error())?;
            read = read.saturating_add(chunk.len());
            if limit.is_some_and(|limit| read > limit) {
                return Err(Unanswered::TooLong.into_error());
            }
            Ok(Buffer::from(chunk))
        });
        // hyper fails a body shorter than its `Content-Length`, and a `HEAD` answer has none.
        Ok(Response::from_parts(parts, HttpBody::new(stream, None)))
    }
}

/// A request's body from `OpenDAL`'s buffer, with a signal once its last byte is handed over.
struct Sending {
    buffer: Buffer,
    sent: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Sending {
    fn new(buffer: Buffer) -> (Self, tokio::sync::oneshot::Receiver<()>) {
        let (done, sent) = tokio::sync::oneshot::channel();
        let mut body = Self {
            buffer,
            sent: Some(done),
        };
        body.signal_when_sent();
        (body, sent)
    }

    fn signal_when_sent(&mut self) {
        if self.buffer.is_empty()
            && let Some(done) = self.sent.take()
        {
            let _receiver_gone = done.send(());
        }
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
        let next = Iterator::next(&mut this.buffer);
        this.signal_when_sent();
        Poll::Ready(next.map(|bytes| Ok(Frame::data(bytes))))
    }

    fn is_end_stream(&self) -> bool {
        self.buffer.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(u64::try_from(self.buffer.len()).unwrap_or(u64::MAX))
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
    async fn a_body_signals_once_its_last_byte_is_handed_over() {
        let buffer = Buffer::from(vec![Bytes::from_static(b"ab"), Bytes::from_static(b"c")]);
        let (body, mut sent) = Sending::new(buffer);
        assert_eq!(http_body::Body::size_hint(&body).exact(), Some(3));
        assert!(sent.try_recv().is_err());
        let bytes = body.collect().await.unwrap().to_bytes();
        assert_eq!(&bytes[..], b"abc");
        assert!(sent.await.is_ok());
        let (_empty, sent) = Sending::new(Buffer::new());
        assert!(sent.await.is_ok());
    }
}
