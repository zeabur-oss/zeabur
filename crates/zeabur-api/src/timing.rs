//! Each answer says in `Server-Timing` how long it took and how much of that waited on
//! kube-apiserver, so the browser's network panel shows where the time went: `kube` is the time
//! at least one request to kube-apiserver was open, with the number of requests, and `total` is
//! the whole answer (see `zeabur_kube::timing`).

use std::time::{Duration, Instant};

use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

const SERVER_TIMING: HeaderName = HeaderName::from_static("server-timing");

/// Adds `Server-Timing` to every answer.
pub(crate) async fn server_timing(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let (mut response, calls) = zeabur_kube::timing::measured(next.run(request)).await;
    let value = format!(
        "kube;dur={:.1};desc=\"{} requests\", total;dur={:.1}",
        millis(calls.open),
        calls.count,
        millis(started.elapsed()),
    );
    if let Ok(value) = HeaderValue::from_str(&value) {
        response.headers_mut().insert(SERVER_TIMING, value);
    }
    response
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
