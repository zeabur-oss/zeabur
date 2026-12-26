//! How a service's history is read from a store (the metrics store, the log store): through Zeabur
//! Proxy when Zeabur has one, else from the store as the person (see
//! [`crate::settings::store_text`]). Who may
//! read what each way is in [`crate::services::metrics`].

use futures_util::future::BoxFuture;
use zeabur_core::problem::Status;
use zeabur_kube::UserToken;

use crate::services::proxy::{ZeaburProxy, detail, has_no_store};
use crate::settings::{StoreRead, store_text};

/// What Zeabur Proxy serves of a store.
#[derive(Clone, Copy)]
pub(crate) struct Backend {
    /// Where its paths start.
    prefix: &'static str,
    /// The resource whose `get` it checks in the project's namespace.
    resource: &'static str,
}

/// The metrics store.
pub(crate) const METRICS: Backend = Backend {
    prefix: "/metrics",
    resource: "metrics.proxy.zeabur.com",
};

/// The log store.
pub(crate) const LOGS: Backend = Backend {
    prefix: "/logs",
    resource: "logs.proxy.zeabur.com",
};

/// The requests in the log store, which are in Traefik's lines and not in the project's.
pub(crate) const REQUESTS: Backend = Backend {
    prefix: "/requests",
    resource: "logs.proxy.zeabur.com",
};

/// Where a history is read from.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    /// The store's Service, as the person.
    Store(StoreRead<'a>),
    /// Zeabur Proxy, holding every query to the project's namespace.
    Proxy(&'a dyn ZeaburProxy, &'a UserToken, &'a str, Backend),
}

/// Why a read gave no values.
pub(crate) enum Missed {
    /// Zeabur Proxy serves no such store: read the store directly.
    NoProxyBackend,
    /// Zeabur Proxy could not reach the store: `404` when it is not installed, else that it did not
    /// answer.
    ProxyBackendDown(Status),
    /// Why: `404` when there is no store, a refusal with the right it needs, else that it did not
    /// answer.
    Failed(Status),
}

impl From<Missed> for Status {
    fn from(missed: Missed) -> Self {
        match missed {
            Missed::Failed(status) | Missed::ProxyBackendDown(status) => status,
            Missed::NoProxyBackend => Self::from_code(503, "Zeabur Proxy did not reach the store."),
        }
    }
}

/// The right Zeabur Proxy checks, named for the interface.
fn proxy_refused(backend: Backend, project: &str, message: String) -> Status {
    let mut status = Status::forbidden("", backend.resource, message);
    if let Some(details) = status.details.as_mut() {
        project.clone_into(&mut details.name);
    }
    status
}

/// `GET path` of the store with the query `encoded`, as the person: the store's body, which the
/// caller decodes.
pub(crate) async fn fetch(source: Source<'_>, path: &str, encoded: &str) -> Result<String, Missed> {
    match source {
        Source::Store(read) => store_text(read, &format!("{path}?{encoded}"))
            .await
            .map_err(Missed::Failed),
        Source::Proxy(proxy, token, project, backend) => {
            let namespace = form_urlencoded::Serializer::new(String::new())
                .append_pair("namespace", project)
                .finish();
            let answer = proxy
                .get(
                    token,
                    format!("{}{path}?{namespace}&{encoded}", backend.prefix),
                )
                .await
                .map_err(|error| {
                    Missed::Failed(Status::from_code(
                        503,
                        format!("Zeabur Proxy did not answer: {error}"),
                    ))
                })?;
            match answer.status {
                200 => String::from_utf8(answer.body)
                    .map_err(|error| Missed::Failed(Status::from_code(502, error.to_string()))),
                400 => Err(Missed::Failed(Status::from_code(400, detail(&answer.body)))),
                404 if has_no_store(&answer.body) => Err(Missed::ProxyBackendDown(
                    Status::from_code(404, detail(&answer.body)),
                )),
                404 => Err(Missed::NoProxyBackend),
                502 => Err(Missed::ProxyBackendDown(Status::from_code(
                    503,
                    detail(&answer.body),
                ))),
                403 => Err(Missed::Failed(proxy_refused(
                    backend,
                    project,
                    detail(&answer.body),
                ))),
                _ => Err(Missed::Failed(Status::from_code(503, detail(&answer.body)))),
            }
        }
    }
}

/// Runs `read` through Zeabur Proxy when there is one for this request, else (or when the proxy
/// serves no such store) directly. With the proxy down, it reads directly too, so an
/// administrator learns that there is no store. The flag says whether the answer is the
/// proxy's.
pub(crate) async fn read<'a, T>(
    through_proxy: Option<Source<'a>>,
    direct: Source<'a>,
    read: impl Fn(Source<'a>) -> BoxFuture<'a, Result<T, Missed>>,
) -> (Result<T, Missed>, bool) {
    let Some(source) = through_proxy else {
        return (read(direct).await, false);
    };
    match read(source).await {
        Err(Missed::NoProxyBackend) => (read(direct).await, false),
        Err(Missed::ProxyBackendDown(down)) => match read(direct).await {
            Err(Missed::Failed(status)) if status.is_refusal() => (Err(Missed::Failed(down)), true),
            other => (other, false),
        },
        other => (other, true),
    }
}
