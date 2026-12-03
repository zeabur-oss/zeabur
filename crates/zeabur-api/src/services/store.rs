//! How a service's history is read from a store (the metrics store, the log store): through Zeabur
//! Proxy when Zeabur has one, else through kube-apiserver's service proxy as the person. Who may
//! read what each way is in [`crate::services::history`].

use futures_util::future::BoxFuture;
use zeabur_core::problem::KubernetesStatus;
use zeabur_kube::{Cluster, ServicePort, UserToken};

use crate::services::proxy::{ZeaburProxy, detail};
use crate::settings::{ProxyFailure, StoreState, proxy_refusal, proxy_text};
use crate::views::UnreadableView;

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

/// Where a history is read from.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    /// The store's Service through kube-apiserver's service proxy.
    Store(&'a dyn Cluster, &'a ServicePort),
    /// Zeabur Proxy, holding every query to the project's namespace.
    Proxy(&'a dyn ZeaburProxy, &'a UserToken, &'a str, Backend),
}

/// Why a read gave no values.
pub(crate) enum Missed {
    /// Zeabur Proxy serves no such store: read the store directly.
    NoProxyBackend,
    /// Zeabur Proxy could not reach the store, which may not be installed yet; its words.
    ProxyBackendDown(String),
    /// The state it means, the right that is missing, and the words.
    Failed(StoreState, Option<UnreadableView>, String),
}

impl Missed {
    /// The state it means, the right that is missing, and the words to show.
    pub(crate) fn into_failure(self) -> (StoreState, Option<UnreadableView>, String) {
        match self {
            Self::Failed(state, refusal, message) => (state, refusal, message),
            Self::NoProxyBackend | Self::ProxyBackendDown(_) => (
                StoreState::Unavailable,
                None,
                "Zeabur Proxy did not reach the store.".to_owned(),
            ),
        }
    }
}

/// The right Zeabur Proxy checks, named for the interface.
fn proxy_refused(backend: Backend, project: &str, message: String) -> UnreadableView {
    UnreadableView {
        resource: format!("{} ({project})", backend.resource),
        kubernetes: KubernetesStatus::new(403, "Forbidden", message),
    }
}

/// `GET path` of the store with the query `encoded`, as the person: the store's body, which the
/// caller decodes.
pub(crate) async fn fetch(source: Source<'_>, path: &str, encoded: &str) -> Result<String, Missed> {
    match source {
        Source::Store(cluster, service) => {
            proxy_text(cluster, service, &format!("{path}?{encoded}"))
                .await
                .map_err(
                    |ProxyFailure {
                         state,
                         status,
                         message,
                     }| {
                        let refusal = (state == StoreState::Unreadable)
                            .then_some(status)
                            .flatten()
                            .map(|status| proxy_refusal(service, status));
                        Missed::Failed(state, refusal, message)
                    },
                )
        }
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
                    Missed::Failed(
                        StoreState::Unavailable,
                        None,
                        format!("Zeabur Proxy did not answer: {error}"),
                    )
                })?;
            match answer.status {
                200 => String::from_utf8(answer.body).map_err(|error| {
                    Missed::Failed(StoreState::Unavailable, None, error.to_string())
                }),
                404 => Err(Missed::NoProxyBackend),
                502 => Err(Missed::ProxyBackendDown(detail(&answer.body))),
                403 => {
                    let message = detail(&answer.body);
                    Err(Missed::Failed(
                        StoreState::Unreadable,
                        Some(proxy_refused(backend, project, message.clone())),
                        message,
                    ))
                }
                _ => Err(Missed::Failed(
                    StoreState::Unavailable,
                    None,
                    detail(&answer.body),
                )),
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
        Err(Missed::ProxyBackendDown(message)) => match read(direct).await {
            Err(Missed::Failed(StoreState::Unreadable, ..)) => (
                Err(Missed::Failed(StoreState::Unavailable, None, message)),
                true,
            ),
            other => (other, false),
        },
        other => (other, true),
    }
}
