//! Zeabur Proxy (`crates/zeabur-proxy`) as Zeabur reaches it: it reads log and usage history for
//! one namespace, as the person whose token Zeabur passes on.

use std::future::Future;
use std::pin::Pin;

use serde::Deserialize;
use zeabur_kube::UserToken;

/// Zeabur Proxy, as Zeabur reaches it.
pub trait ZeaburProxy: Send + Sync {
    /// `GET path_and_query` with `token` as the bearer token.
    fn get<'a>(
        &'a self,
        token: &'a UserToken,
        path_and_query: String,
    ) -> Pin<Box<dyn Future<Output = Result<ProxyAnswer, String>> + Send + 'a>>;
}

/// What Zeabur Proxy answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyAnswer {
    /// The HTTP status.
    pub status: u16,
    /// The body.
    pub body: Vec<u8>,
}

/// The part of the proxy's problem that [`detail`] reads.
#[derive(Deserialize)]
struct ProblemDetail {
    detail: String,
}

/// The part of the proxy's problem that [`has_no_store`] reads.
#[derive(Deserialize)]
struct ProblemCode {
    code: String,
}

/// Whether the proxy's `404` says that the store is not installed, and not that the proxy serves no
/// such store.
pub(crate) fn has_no_store(body: &[u8]) -> bool {
    serde_json::from_slice::<ProblemCode>(body).is_ok_and(|problem| problem.code == "no_backend")
}

/// The `detail` of the proxy's problem, else its body as text.
pub(crate) fn detail(body: &[u8]) -> String {
    serde_json::from_slice::<ProblemDetail>(body).map_or_else(
        |_| String::from_utf8_lossy(body).trim().to_owned(),
        |problem| problem.detail,
    )
}
