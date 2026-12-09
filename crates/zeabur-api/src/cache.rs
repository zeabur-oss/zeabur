//! No API answer is kept by a browser or a proxy.
//!
//! Every response under `/api` carries `Cache-Control: no-store`, which tells a cache it "MUST NOT
//! store any part of either the immediate request or the response" [rfc9111] (§5.2.2.5).
//! Answers are read as the person making the request and include values such as environment
//! variables, so they stay out of the browser's disk cache. Nothing is lost by it: the interface
//! polls a few kilobytes and keeps its own copy in memory, and a revalidation would still read
//! kube-apiserver as for a full answer. A handler that sets its own `Cache-Control` keeps it.
//!
//! Every response under `/api` also carries `X-Content-Type-Options: nosniff`, so a browser reads
//! an answer only as its `Content-Type` says [fetch] (§3.5).
//!
//! # References
//!
//! - [rfc9111] R. Fielding, M. Nottingham and J. Reschke, Eds., "HTTP Caching," RFC 9111, IETF,
//!   June 2022. <https://www.rfc-editor.org/rfc/rfc9111>
//!
//! - [fetch] WHATWG, "Fetch Standard," Living Standard. <https://fetch.spec.whatwg.org/#x-content-type-options-header>
//!
//! [rfc9111]: https://www.rfc-editor.org/rfc/rfc9111
//! [fetch]: https://fetch.spec.whatwg.org/#x-content-type-options-header

use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

/// Adds `Cache-Control: no-store` to every answer that has no `Cache-Control` of its own, and
/// `X-Content-Type-Options: nosniff` to every answer.
pub(crate) async fn answer_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}
