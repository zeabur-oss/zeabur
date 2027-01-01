#![doc = include_str!("../README.md")]
//! # Identity
//!
//! A [`UserClient`] is built from two separate things: a [`ClusterEndpoint`] (where
//! kube-apiserver is and how to trust its certificate) and the person's credential. The endpoint
//! type has no field for a credential, and [`ClusterEndpoint::in_cluster`] reads only the
//! address and the CA bundle of the pod's service account, never its token. So the only identity
//! a request from this crate can carry is the one the person brought, and kube-apiserver
//! authorises it with that person's own RBAC rights [k8s-authn] [k8s-authz]. The exception
//! is [`UserClient::with_token_file`]: Zeabur's own service account, which the chart lets into
//! the terminal namespace (see `zeabur_api::tools`) and to the ConfigMap `zeabur-catalog` (see
//! `zeabur_api::cluster::catalog`), and the service account of the chart's hook Job, which is the
//! person `zeabur components install` acts as. Zeabur does not impersonate: impersonation would
//! need `impersonate` rights on Zeabur's service account, which would then be able to do anything
//! any user can [k8s-impersonation].
//!
//! # References
//!
//! - [k8s-authn] The Kubernetes Authors, "Authenticating," Kubernetes Documentation. <https://kubernetes.io/docs/reference/access-authn-authz/authentication/>
//! - [k8s-authz] The Kubernetes Authors, "Using RBAC Authorization," Kubernetes Documentation. <https://kubernetes.io/docs/reference/access-authn-authz/rbac/>
//! - [k8s-impersonation] The Kubernetes Authors, "User impersonation," in "Authenticating,"
//!   Kubernetes Documentation.
//!   <https://kubernetes.io/docs/reference/access-authn-authz/authentication/#user-impersonation>
//!
//! [k8s-authn]: https://kubernetes.io/docs/reference/access-authn-authz/authentication/
//! [k8s-authz]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/
//! [k8s-impersonation]: https://kubernetes.io/docs/reference/access-authn-authz/authentication/#user-impersonation

#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use http_body_util::BodyExt as _;

mod adapter;
pub mod files;
pub mod forward;
pub mod gateway_class;
pub mod helm_controller;
pub mod kind_schema;
mod listed;
mod logs;
#[cfg(feature = "memory")]
pub mod memory;
mod names;
pub mod objects;
pub mod port;
#[cfg(feature = "memory")]
pub mod recording;
mod request;
mod secrets;
pub mod timing;
mod wide;
mod write;

pub use adapter::kube_status;
/// The Kubernetes object types, for the Kubernetes version Zeabur supports at minimum (1.34).
pub use k8s_openapi;
/// An object of a kind Zeabur has no struct for, as the cluster port answers it.
///
/// Edge: the generic read and write paths carry objects of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "the generic read and write paths carry objects of any kind"
)]
pub use kube::api::DynamicObject;
pub use listed::Listed;
pub use logs::unavailable_log;
pub use objects::{AccessRule, AccessRules, ResourceRef, ServedResource};
pub use port::{
    Answer, Cluster, ClusterError, ClusterEvents, ClusterExt, ClusterPod, ClusterPods,
    ClusterWorkload, ClusterWorkloads, ContainerResources, ExecRequest, ExecSession, ExecStream,
    ExitStatus, FIELD_MANAGER, GatewayRef, Identity, IssuedToken, ListForm, ListRequest, LogLines,
    LogOptions, NamespaceObjects, ObjectTarget, PodWorkload, Preconditions, RawList, Reduced,
    Resize, SecretSummary, ServicePort, TerminalSize, Unreadable, WriteBody, WriteRequest, Written,
    read_error,
};
use secrecy::{ExposeSecret as _, SecretString};

/// Where kube-apiserver is and how to verify it. Holds no credential.
///
/// Its clones share one pool of connections, so the connections open at once follow the requests in
/// flight, not the number of signed-in people. Each request carries its person's bearer token,
/// which kube-apiserver authenticates on its own [k8s-authn]. The CA bundle is re-read, so a
/// rotated bundle is picked up.
///
/// [k8s-authn]: https://kubernetes.io/docs/reference/access-authn-authz/authentication/
#[derive(Clone)]
pub struct ClusterEndpoint {
    url: http::Uri,
    root_certs: Option<Vec<Vec<u8>>>,
    root_cert_file: Option<PathBuf>,
    tls_server_name: Option<String>,
    pool: Arc<Mutex<Option<Pool>>>,
}

impl fmt::Debug for ClusterEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClusterEndpoint")
            .field("url", &self.url)
            .field("tls_server_name", &self.tls_server_name)
            .finish_non_exhaustive()
    }
}

impl ClusterEndpoint {
    /// The cluster this pod runs in: the address from the environment and the service account's
    /// CA bundle (re-read when it rotates). The service account's token is not read.
    ///
    /// # Errors
    ///
    /// When the pod has no service account mount or the environment lacks the API address.
    pub fn in_cluster() -> Result<Self, ConnectError> {
        Ok(Self::from_config(
            kube::Config::incluster().map_err(|e| ConnectError::Endpoint(e.to_string()))?,
        ))
    }

    /// The address and trust settings of a kube-rs configuration, without its credentials.
    #[must_use]
    pub fn from_config(config: kube::Config) -> Self {
        Self {
            url: config.cluster_url,
            root_certs: config.root_cert,
            root_cert_file: config.root_cert_file,
            tls_server_name: config.tls_server_name,
            pool: Arc::default(),
        }
    }

    fn config(&self) -> kube::Config {
        let mut config = kube::Config::new(self.url.clone());
        config.root_cert.clone_from(&self.root_certs);
        config.root_cert_file.clone_from(&self.root_cert_file);
        config.tls_server_name.clone_from(&self.tls_server_name);
        config
    }

    /// The endpoint's pool, made on first use. It is made from [`Self::config`], which has no
    /// credential, so its connections present no client certificate.
    fn pool(&self) -> Result<Pool, ConnectError> {
        let mut slot = self.pool.lock().unwrap_or_else(PoisonError::into_inner);
        let pool = match slot.as_ref() {
            Some(pool) => pool.clone(),
            None => slot.insert(pool(&self.config(), POOL_IDLE)?).clone(),
        };
        drop(slot);
        Ok(pool)
    }
}

/// A bearer token a person presented (in the cluster, an access token issued by Zeabur Identity).
///
/// It holds the token and one `Authorization` header value made from it. Clones share both, and
/// every request that carries the token sends that header value.
#[derive(Clone)]
pub struct UserToken(Arc<Bearer>);

struct Bearer {
    token: SecretString,
    authorization: http::HeaderValue,
}

impl UserToken {
    /// Wraps a token. It is never logged or printed.
    ///
    /// # Errors
    ///
    /// When the token cannot be part of an HTTP header.
    pub fn new(token: SecretString) -> Result<Self, ConnectError> {
        let value = zeabur_core::secret::join(&["Bearer ", token.expose_secret()]);
        // The conversion moves the buffer into the header value. It does not copy it.
        let mut authorization =
            http::HeaderValue::try_from(value).map_err(|_invalid| ConnectError::Token)?;
        authorization.set_sensitive(true);
        Ok(Self(Arc::new(Bearer {
            token,
            authorization,
        })))
    }

    /// The token.
    #[must_use]
    pub fn secret(&self) -> &SecretString {
        &self.0.token
    }

    /// `Bearer <token>`, marked sensitive.
    #[must_use]
    pub fn authorization(&self) -> &http::HeaderValue {
        &self.0.authorization
    }
}

impl fmt::Debug for UserToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UserToken(…)")
    }
}

/// The time for one cluster call, including retries. For a stream only the opening is timed.
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

/// A connection to kube-apiserver that acts as one person.
#[derive(Clone)]
pub struct UserClient {
    client: kube::Client,
    name: Option<String>,
    deadline: std::time::Duration,
}

impl fmt::Debug for UserClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserClient").finish_non_exhaustive()
    }
}

impl UserClient {
    /// Acts as the holder of `token`.
    ///
    /// # Errors
    ///
    /// When the TLS or HTTP client cannot be built.
    pub fn with_token(endpoint: &ClusterEndpoint, token: &UserToken) -> Result<Self, ConnectError> {
        let authorization = token.authorization().clone();
        Ok(Self {
            client: client(endpoint.config(), endpoint.pool()?, Some(authorization))?,
            name: None,
            deadline: DEADLINE,
        })
    }

    /// Acts as the holder of the token in `path`, which is read again as it rotates. Only for
    /// Zeabur's own service account in the terminal namespace (see `zeabur_api::tools`), and for
    /// the service account `zeabur components install` acts as.
    ///
    /// # Errors
    ///
    /// When the TLS or HTTP client cannot be built, or the file cannot be read.
    pub fn with_token_file(
        endpoint: &ClusterEndpoint,
        path: &std::path::Path,
    ) -> Result<Self, ConnectError> {
        let mut config = endpoint.config();
        config.auth_info.token_file = Some(path.to_string_lossy().into_owned());
        Ok(Self {
            client: client(config, endpoint.pool()?, None)?,
            name: None,
            deadline: DEADLINE,
        })
    }

    /// Acts as the person at this machine, with a kubeconfig context (the current one when
    /// `context` is `None`). This is local mode: the credential is theirs, whatever it is.
    ///
    /// # Errors
    ///
    /// When the kubeconfig cannot be read or names no usable context.
    pub async fn from_kubeconfig(context: Option<&str>) -> Result<Self, ConnectError> {
        let kubeconfig = kube::config::Kubeconfig::read()
            .map_err(|e| ConnectError::Kubeconfig(e.to_string()))?;
        Self::in_context(kubeconfig, context).await
    }

    /// Acts as the person at this machine, with the context `context` of `kubeconfig`, already
    /// read (the desktop app reads each file on its own instead of merging `KUBECONFIG`).
    ///
    /// # Errors
    ///
    /// When the kubeconfig names no usable context.
    pub async fn from_kubeconfig_with(
        kubeconfig: kube::config::Kubeconfig,
        context: &str,
    ) -> Result<Self, ConnectError> {
        Self::in_context(kubeconfig, Some(context)).await
    }

    async fn in_context(
        kubeconfig: kube::config::Kubeconfig,
        context: Option<&str>,
    ) -> Result<Self, ConnectError> {
        let options = kube::config::KubeConfigOptions {
            context: context.map(str::to_owned),
            ..kube::config::KubeConfigOptions::default()
        };
        let name = cluster_of(kubeconfig.clone(), context);
        // kube-rs also takes HTTPS_PROXY, for every address: it leaves NO_PROXY out.
        let proxied = kubeconfig.clusters.iter().any(|named| {
            Some(&named.name) == name.as_ref()
                && named
                    .cluster
                    .as_ref()
                    .and_then(|cluster| cluster.proxy_url.as_deref())
                    .is_some_and(|url| !url.is_empty())
        });
        if proxied {
            return Err(ConnectError::Proxy);
        }
        let config = kube::Config::from_custom_kubeconfig(kubeconfig, &options)
            .await
            .map_err(|e| ConnectError::Kubeconfig(e.to_string()))?;
        Self::from_kube_config(config, name)
    }

    /// A kubeconfig may name a client certificate, which binds a connection itself to the
    /// person, so this client keeps a pool of its own.
    fn from_kube_config(config: kube::Config, name: Option<String>) -> Result<Self, ConnectError> {
        let pool = pool(&config, POOL_IDLE)?;
        client(config, pool, None).map(|client| Self {
            client,
            name,
            deadline: DEADLINE,
        })
    }

    /// What Zeabur publishes about itself in the ConfigMap [`INFO_CONFIG_MAP`] in
    /// [`INFO_NAMESPACE`], which every signed-in person may read. Empty when the cluster has
    /// none.
    ///
    /// # Errors
    ///
    /// When kube-apiserver cannot be reached or refuses the read.
    pub async fn zeabur_info(&self) -> Result<ZeaburInfo, ConnectError> {
        let maps = kube::Api::<k8s_openapi::api::core::v1::ConfigMap>::namespaced(
            self.client.clone(),
            INFO_NAMESPACE,
        );
        let map = adapter::within(self.deadline, async {
            Ok(maps.get_opt(INFO_CONFIG_MAP).await?)
        })
        .await
        .map_err(|e| ConnectError::Read(e.to_string()))?;
        Ok(map.map_or_default(info_of))
    }

    /// The underlying kube-rs client, bound to this person.
    #[must_use]
    pub const fn kube(&self) -> &kube::Client {
        &self.client
    }
}

/// The data of the ConfigMap [`INFO_CONFIG_MAP`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZeaburInfo {
    /// The registry Zeabur Builder pushes to, such as `zot.zot.svc:5000`.
    pub registry: Option<String>,
}

fn info_of(map: k8s_openapi::api::core::v1::ConfigMap) -> ZeaburInfo {
    let mut data = map.data.unwrap_or_default();
    let mut take = |key: &str| {
        let value = data.remove(key)?;
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    };
    ZeaburInfo {
        registry: take("registry"),
    }
}

/// The namespace every signed-in person may read, as kubeadm's cluster-info lives in.
pub const INFO_NAMESPACE: &str = "kube-public";
/// The ConfigMap whose `registry` is where Zeabur Builder pushes to.
pub const INFO_CONFIG_MAP: &str = "zeabur-info";

/// How long a connection to kube-apiserver stays open unused.
const POOL_IDLE: std::time::Duration = std::time::Duration::from_secs(30);

/// How many requests one pool has open at a time; more wait for their turn. Each open request has
/// a connection of its own, and its TLS state and buffers take about 100 KiB. Without a bound, a
/// few people who open a page together open hundreds.
///
/// The pool keeps as many idle ones: a request that finds none starts a connection and also waits
/// for one to come back. When that is sooner, the new connection goes to the pool unused.
const OPEN_REQUESTS: usize = 64;

type Connections = hyper_util::client::legacy::Client<
    hyper_timeout::TimeoutConnector<
        hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    >,
    kube::client::Body,
>;

/// Connections to kube-apiserver, and the turns ([`OPEN_REQUESTS`]) of the requests on them.
#[derive(Clone)]
struct Pool {
    connections: Connections,
    turns: Arc<tokio::sync::Semaphore>,
}

impl Pool {
    /// Sends `request` when it is its turn, which ends when the body of the answer is read or
    /// dropped. A request that [`stays_open`] takes no turn.
    async fn send(
        self,
        request: http::Request<kube::client::Body>,
    ) -> Result<
        http::Response<impl hyper::body::Body<Data = hyper::body::Bytes, Error = hyper::Error>>,
        tower::BoxError,
    > {
        let turn = if stays_open(&request) {
            None
        } else {
            Some(self.turns.acquire_owned().await?)
        };
        let answer = self.connections.request(request).await?;
        Ok(answer.map(|body| {
            body.map_frame(move |frame| {
                let _held = &turn;
                frame
            })
        }))
    }
}

/// Whether `request` stays open for as long as a person looks at its answer: a followed log,
/// or a session in a container. If these took turns, a few open terminals would stop every
/// page.
fn stays_open<B>(request: &http::Request<B>) -> bool {
    request.headers().contains_key(http::header::UPGRADE)
        || request
            .uri()
            .query()
            .is_some_and(|query| query.split('&').any(|pair| pair == "follow=true"))
}

fn refused(error: &kube::Error) -> ConnectError {
    ConnectError::Client(error.to_string())
}

/// The connections of kube-rs's default client (`kube::Client::try_from`): TLS as `config`
/// says, its connect, read and write timeouts, in a pool that closes idle connections. The
/// default pool has no timer, so it keeps every connection a burst of requests opened for as
/// long as the pool lives.
fn pool(config: &kube::Config, idle: std::time::Duration) -> Result<Pool, ConnectError> {
    use kube::client::ConfigExt as _;
    let mut http = hyper_util::client::legacy::connect::HttpConnector::new();
    http.enforce_http(false);
    let https = config
        .rustls_https_connector_with_connector(http)
        .map_err(|e| refused(&e))?;
    let mut timed = hyper_timeout::TimeoutConnector::new(https);
    timed.set_connect_timeout(config.connect_timeout);
    timed.set_read_timeout(config.read_timeout);
    timed.set_write_timeout(config.write_timeout);
    Ok(Pool {
        connections: hyper_util::client::legacy::Client::builder(
            hyper_util::rt::TokioExecutor::new(),
        )
        .pool_timer(hyper_util::rt::TokioTimer::new())
        .pool_idle_timeout(idle)
        .pool_max_idle_per_host(OPEN_REQUESTS)
        .build(timed),
        turns: Arc::new(tokio::sync::Semaphore::new(OPEN_REQUESTS)),
    })
}

#[derive(Clone)]
struct ReadRetry(kube::client::retry::RetryPolicy);

impl<B> tower::retry::Policy<http::Request<kube::client::Body>, http::Response<B>, tower::BoxError>
    for ReadRetry
{
    type Future = tokio::time::Sleep;

    fn retry(
        &mut self,
        request: &mut http::Request<kube::client::Body>,
        result: &mut Result<http::Response<B>, tower::BoxError>,
    ) -> Option<Self::Future> {
        self.0.retry(request, result)
    }

    fn clone_request(
        &mut self,
        request: &http::Request<kube::client::Body>,
    ) -> Option<http::Request<kube::client::Body>> {
        // Exec and port forwarding open WebSockets with GET.
        if request.method() != http::Method::GET
            || request.headers().contains_key(http::header::UPGRADE)
        {
            return None;
        }
        tower::retry::Policy::<_, http::Response<B>, tower::BoxError>::clone_request(
            &mut self.0,
            request,
        )
    }
}

/// The layers of kube-rs's default client (retry, auth, extra headers, tracing) over `pool`.
/// Each request carries `authorization` if it is set, else the credential of `config`.
fn client(
    config: kube::Config,
    pool: Pool,
    authorization: Option<http::HeaderValue>,
) -> Result<kube::Client, ConnectError> {
    use kube::client::ConfigExt as _;
    use kube::client::retry::RetryPolicy;
    use tower_http::classify::ServerErrorsFailureClass;
    let service = tower::ServiceBuilder::new()
        .layer(config.base_uri_layer())
        .option_layer(
            config
                .default_retry
                .then(|| tower::retry::RetryLayer::new(ReadRetry(RetryPolicy::server_retry()))),
        )
        .option_layer(config.auth_layer().map_err(|e| refused(&e))?)
        .option_layer(authorization.map(|value| {
            tower::util::MapRequestLayer::new(move |mut request: http::Request<_>| {
                request
                    .headers_mut()
                    .insert(http::header::AUTHORIZATION, value.clone());
                request
            })
        }))
        .layer(config.extra_headers_layer().map_err(|e| refused(&e))?)
        // kube-rs's request tracing, with its span and fields (OpenTelemetry's HTTP client
        // conventions).
        .layer(
            tower_http::trace::TraceLayer::new_for_http()
                .make_span_with(|request: &http::Request<kube::client::Body>| {
                    tracing::debug_span!(
                        "HTTP",
                        http.method = %request.method(),
                        http.url = %request.uri(),
                        http.status_code = tracing::field::Empty,
                        otel.name = request.extensions().get::<&'static str>().unwrap_or(&"HTTP"),
                        otel.kind = "client",
                        otel.status_code = tracing::field::Empty,
                    )
                })
                .on_request(|_: &http::Request<kube::client::Body>, _: &tracing::Span| {
                    tracing::debug!("requesting");
                })
                .on_response(
                    |response: &http::Response<_>, _: std::time::Duration, span: &tracing::Span| {
                        let status = response.status();
                        span.record("http.status_code", status.as_u16());
                        if status.is_client_error() || status.is_server_error() {
                            span.record("otel.status_code", "ERROR");
                        }
                    },
                )
                .on_body_chunk(())
                .on_eos(
                    |_: Option<&http::HeaderMap>, _: std::time::Duration, _: &tracing::Span| {
                        tracing::debug!("stream closed");
                    },
                )
                .on_failure(
                    |class: ServerErrorsFailureClass,
                     _: std::time::Duration,
                     span: &tracing::Span| {
                        span.record("otel.status_code", "ERROR");
                        match class {
                            ServerErrorsFailureClass::StatusCode(status) => {
                                span.record("http.status_code", status.as_u16());
                                tracing::error!("failed with status {status}");
                            }
                            ServerErrorsFailureClass::Error(error) => {
                                tracing::error!("failed with error {error}");
                            }
                        }
                    },
                ),
        )
        .map_future(|response| {
            let start = std::time::Instant::now();
            async move {
                let _request = timing::Request(start);
                response.await
            }
        })
        .service_fn(move |request| pool.clone().send(request));
    Ok(kube::Client::new(service, config.default_namespace))
}

/// The kubeconfig's name for the cluster `context` (the current context when `None`) uses, as
/// `kubectl config get-contexts` shows it; `None` when it names no such context.
fn cluster_of(kubeconfig: kube::config::Kubeconfig, context: Option<&str>) -> Option<String> {
    context_of(kubeconfig, context)
        .map(|c| c.cluster)
        .filter(|cluster| !cluster.is_empty())
}

/// The namespace that the kubeconfig's context `context` (the current one when `None`) sets.
/// `None` when the context sets none: [`kube::Config`] puts `default` in its place.
#[must_use]
pub fn kubeconfig_namespace(context: Option<&str>) -> Option<String> {
    namespace_of(kube::config::Kubeconfig::read().ok()?, context)
}

fn namespace_of(kubeconfig: kube::config::Kubeconfig, context: Option<&str>) -> Option<String> {
    context_of(kubeconfig, context)?
        .namespace
        .filter(|namespace| !namespace.is_empty())
}

fn context_of(
    kubeconfig: kube::config::Kubeconfig,
    context: Option<&str>,
) -> Option<kube::config::Context> {
    let context = context.map(str::to_owned).or(kubeconfig.current_context)?;
    kubeconfig
        .contexts
        .into_iter()
        .find(|named| named.name == context)?
        .context
}

/// Why a [`UserClient`] could not be built.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// The in-cluster address or CA bundle is missing.
    #[error("cannot find the cluster this pod runs in: {0}")]
    Endpoint(String),
    /// The kubeconfig could not be used.
    #[error("cannot use the kubeconfig: {0}")]
    Kubeconfig(String),
    /// The local client requires a direct connection.
    #[error("Zeabur can't use the proxy that this kubeconfig sets (proxy-url).")]
    Proxy,
    /// The HTTP client could not be built.
    #[error("cannot build the Kubernetes client: {0}")]
    Client(String),
    /// A ConfigMap Zeabur publishes could not be read.
    #[error("cannot read {INFO_NAMESPACE}/{INFO_CONFIG_MAP}: {0}")]
    Read(String),
    /// The token has a character that an HTTP header cannot carry.
    #[error("the token is not a valid bearer token")]
    Token,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeabur_info_is_what_the_config_map_says() {
        let map = |data: serde_json::Value| {
            serde_json::from_value::<k8s_openapi::api::core::v1::ConfigMap>(
                serde_json::json!({"metadata": {"name": INFO_CONFIG_MAP}, "data": data}),
            )
            .unwrap()
        };
        assert_eq!(
            info_of(map(serde_json::json!({
                "registry": " zot.zot.svc:5000\n",
                "url": "https://zeabur.example.com",
            }))),
            ZeaburInfo {
                registry: Some("zot.zot.svc:5000".to_owned()),
            }
        );
        assert_eq!(
            info_of(map(serde_json::json!({"registry": ""}))),
            ZeaburInfo::default()
        );
    }

    #[test]
    fn an_endpoint_drops_every_credential_of_the_config_it_came_from() {
        let mut config = kube::Config::new(http::Uri::from_static("https://10.0.0.1:6443"));
        config.auth_info.token = Some(SecretString::from("service-account-token"));
        config.auth_info.token_file = Some("/var/run/secrets/token".to_owned());
        config.auth_info.client_certificate = Some("/cert".to_owned());
        config.auth_info.username = Some("zeabur".to_owned());
        config.auth_info.impersonate = Some("someone".to_owned());

        let rebuilt = ClusterEndpoint::from_config(config).config();
        let auth = rebuilt.auth_info;
        assert!(auth.token.is_none() && auth.token_file.is_none());
        assert!(auth.client_certificate.is_none() && auth.client_key.is_none());
        assert!(auth.username.is_none() && auth.password.is_none());
        assert!(auth.impersonate.is_none() && auth.impersonate_groups.is_none());
        assert!(auth.exec.is_none() && auth.auth_provider.is_none());
        assert_eq!(rebuilt.headers.len(), 0);
    }

    #[test]
    fn the_cluster_is_named_as_the_kubeconfig_names_the_contexts_cluster() {
        let kubeconfig = kube::config::Kubeconfig::from_yaml(
            "apiVersion: v1
kind: Config
current-context: dev
contexts:
- name: dev
  context: {cluster: k3d-dev, user: alice}
- name: prod
  context: {cluster: prod-eu, user: alice}
",
        )
        .unwrap();
        assert_eq!(
            cluster_of(kubeconfig.clone(), None).as_deref(),
            Some("k3d-dev")
        );
        assert_eq!(
            cluster_of(kubeconfig.clone(), Some("prod")).as_deref(),
            Some("prod-eu")
        );
        assert_eq!(cluster_of(kubeconfig, Some("gone")), None);
    }

    #[test]
    fn only_a_namespace_the_context_sets_is_its_namespace() {
        let kubeconfig = kube::config::Kubeconfig::from_yaml(
            "apiVersion: v1
kind: Config
current-context: shop
contexts:
- name: shop
  context: {cluster: k3d-dev, user: ci, namespace: shop}
- name: unset
  context: {cluster: k3d-dev, user: ci}
",
        )
        .unwrap();
        assert_eq!(
            namespace_of(kubeconfig.clone(), None).as_deref(),
            Some("shop")
        );
        assert_eq!(namespace_of(kubeconfig, Some("unset")), None);
    }

    #[tokio::test]
    async fn in_the_cluster_the_api_servers_address_names_nothing() {
        let endpoint = ClusterEndpoint::from_config(kube::Config::new(http::Uri::from_static(
            "https://10.43.0.1:443",
        )));
        let client = UserClient::with_token(&endpoint, &token("t")).unwrap();
        assert_eq!(Cluster::kubeconfig_name(&client), None);
    }

    /// One request off `socket`, `None` once the client has closed it.
    async fn request(socket: &mut tokio::net::TcpStream) -> Option<String> {
        use tokio::io::AsyncReadExt as _;
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = socket.read(&mut buffer).await.unwrap();
            if n == 0 {
                return None;
            }
            request.extend_from_slice(&buffer[..n]);
        }
        Some(String::from_utf8(request).unwrap().to_ascii_lowercase())
    }

    async fn answer(socket: &mut tokio::net::TcpStream) {
        use tokio::io::AsyncWriteExt as _;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
            .await
            .unwrap();
    }

    async fn version(client: &UserClient) -> Result<String, kube::Error> {
        client
            .kube()
            .request_text(http::Request::get("/version").body(Vec::new()).unwrap())
            .await
    }

    async fn listen() -> (tokio::net::TcpListener, http::Uri) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        (listener, url.parse().unwrap())
    }

    fn own_pool(config: kube::Config, idle: std::time::Duration) -> UserClient {
        let pool = pool(&config, idle).unwrap();
        UserClient {
            client: client(config, pool, None).unwrap(),
            name: None,
            deadline: DEADLINE,
        }
    }

    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

    #[tokio::test]
    async fn people_share_the_endpoints_connections_and_each_sends_their_own_token() {
        let (listener, url) = listen().await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut requests = Vec::new();
            while requests.len() < 2
                && let Some(request) = request(&mut socket).await
            {
                requests.push(request);
                answer(&mut socket).await;
            }
            let another =
                tokio::time::timeout(std::time::Duration::from_millis(200), listener.accept())
                    .await
                    .is_ok();
            (requests, another)
        });
        let endpoint = ClusterEndpoint::from_config(kube::Config::new(url));
        let alice = UserClient::with_token(&endpoint, &token("alice-token")).unwrap();
        let bob = UserClient::with_token(&endpoint.clone(), &token("bob-token")).unwrap();
        assert_eq!(version(&alice).await.unwrap(), "{}");
        assert_eq!(version(&bob).await.unwrap(), "{}");
        let (requests, another) = tokio::time::timeout(PATIENCE, server)
            .await
            .unwrap()
            .unwrap();
        assert!(!another, "Bob's request opened a connection of its own");
        let [first, second] = requests.as_slice() else {
            panic!("{requests:?}")
        };
        assert!(first.contains("authorization: bearer alice-token"));
        assert!(second.contains("authorization: bearer bob-token"));
        assert!(!second.contains("alice-token"));
    }

    /// Answers `status` and then `200` on one connection, and counts the requests.
    async fn fails_then_ok(listener: tokio::net::TcpListener, status: http::StatusCode) -> usize {
        use tokio::io::AsyncWriteExt as _;
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut seen = 0;
        while request(&mut socket).await.is_some() {
            seen += 1;
            let reply = if seen == 1 {
                format!("HTTP/1.1 {status}\r\nretry-after: 0\r\ncontent-length: 2\r\n\r\n{{}}")
            } else {
                "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}".to_owned()
            };
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
        seen
    }

    /// The answers kube-rs's policy sends a request again for.
    const PASSING: [http::StatusCode; 3] = [
        http::StatusCode::TOO_MANY_REQUESTS,
        http::StatusCode::SERVICE_UNAVAILABLE,
        http::StatusCode::GATEWAY_TIMEOUT,
    ];

    /// A write that a gateway answers with `504` may be stored, so a second one meets its own
    /// object.
    #[tokio::test]
    async fn writes_and_upgrades_return_the_first_response() {
        let path = "/api/v1/namespaces/shop/pods";
        let requests = || {
            [
                http::Request::post(path),
                http::Request::put(path),
                http::Request::patch(path),
                http::Request::delete(path),
                http::Request::get(path).header(http::header::UPGRADE, "websocket"),
            ]
        };
        for (status, request) in PASSING
            .into_iter()
            .flat_map(|status| requests().map(|request| (status, request)))
        {
            let (listener, url) = listen().await;
            let server = tokio::spawn(fails_then_ok(listener, status));
            let client = own_pool(kube::Config::new(url), POOL_IDLE);
            let response = tokio::time::timeout(
                PATIENCE,
                client
                    .kube()
                    .send(request.body(kube::client::Body::empty()).unwrap()),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(response.status(), status);
            server.abort();
        }
    }

    #[tokio::test]
    async fn local_connections_require_a_context_without_proxy_url() {
        let config = kube::config::Kubeconfig::from_yaml(
            "apiVersion: v1
kind: Config
contexts:
- name: shop
  context: {cluster: dev, user: ci}
clusters:
- name: dev
  cluster: {server: 'https://dev.example', proxy-url: 'http://proxy.example:3128'}
users:
- name: ci
  user: {token: test}
",
        )
        .unwrap();
        let error = UserClient::from_kubeconfig_with(config, "shop")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("proxy-url"), "{error}");
    }

    #[tokio::test]
    async fn a_read_is_sent_again_after_a_passing_failure() {
        for status in PASSING {
            let (listener, url) = listen().await;
            let server = tokio::spawn(fails_then_ok(listener, status));
            let client = own_pool(kube::Config::new(url), std::time::Duration::from_secs(60));
            assert_eq!(version(&client).await.unwrap(), "{}", "{status}");
            drop(client);
            let sent = tokio::time::timeout(PATIENCE, server).await.unwrap();
            assert_eq!(sent.unwrap(), 2, "{status}");
        }
    }

    /// Answers every request except a followed log, whose answer never ends, and tells the most
    /// requests that were open at once.
    async fn crowd(listener: tokio::net::TcpListener, most: Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::Ordering::SeqCst;

        use tokio::io::AsyncWriteExt as _;
        let open = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        while let Ok((mut socket, _)) = listener.accept().await {
            let (open, most) = (Arc::clone(&open), Arc::clone(&most));
            tokio::spawn(async move {
                while let Some(request) = request(&mut socket).await {
                    if request.contains("follow=true") {
                        socket
                            .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
                            .await
                            .unwrap();
                        continue;
                    }
                    most.fetch_max(open.fetch_add(1, SeqCst) + 1, SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    open.fetch_sub(1, SeqCst);
                    answer(&mut socket).await;
                }
            });
        }
    }

    #[tokio::test]
    async fn requests_past_the_bound_wait_and_are_all_answered() {
        let (listener, url) = listen().await;
        let most = Arc::default();
        let server = tokio::spawn(crowd(listener, Arc::clone(&most)));
        let endpoint = ClusterEndpoint::from_config(kube::Config::new(url));
        let people =
            ["alice", "bob"].map(|name| UserClient::with_token(&endpoint, &token(name)).unwrap());
        let reads = people
            .iter()
            .flat_map(|person| std::iter::repeat_n(person, 2 * OPEN_REQUESTS))
            .map(version);
        let answers = tokio::time::timeout(PATIENCE, futures_util::future::join_all(reads))
            .await
            .expect("a waiting request never had its turn");
        assert!(answers.iter().all(Result::is_ok));
        let most = most.load(std::sync::atomic::Ordering::SeqCst);
        assert!(most <= OPEN_REQUESTS, "{most} requests were open at once");
        server.abort();
    }

    #[tokio::test]
    async fn connections_past_the_bound_close_once_they_are_idle() {
        use std::sync::atomic::Ordering::SeqCst;
        // Followed logs take no turn, so each of these opens a connection.
        const LOGS: usize = 2 * OPEN_REQUESTS;
        let (listener, url) = listen().await;
        let open = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&open);
        let server = tokio::spawn(async move {
            let all = Arc::new(tokio::sync::Barrier::new(LOGS));
            while let Ok((mut socket, _)) = listener.accept().await {
                let (open, all) = (Arc::clone(&counted), Arc::clone(&all));
                tokio::spawn(async move {
                    open.fetch_add(1, SeqCst);
                    request(&mut socket).await;
                    all.wait().await;
                    answer(&mut socket).await;
                    request(&mut socket).await;
                    open.fetch_sub(1, SeqCst);
                });
            }
        });
        let client = own_pool(kube::Config::new(url), POOL_IDLE);
        let logs = (0..LOGS).map(|_| {
            let path = "/api/v1/namespaces/a/pods/b/log?follow=true";
            let log = http::Request::get(path).body(Vec::new()).unwrap();
            client.kube().request_text(log)
        });
        let answers = tokio::time::timeout(PATIENCE, futures_util::future::join_all(logs));
        assert!(answers.await.unwrap().iter().all(Result::is_ok));
        zeabur_test_support::wait::until(
            "the connections past the bound to close",
            PATIENCE,
            async || {
                let open = open.load(SeqCst);
                if open <= OPEN_REQUESTS {
                    Ok(())
                } else {
                    Err(open)
                }
            },
        )
        .await;
        server.abort();
    }

    #[tokio::test]
    async fn followed_logs_leave_the_other_requests_their_turn() {
        let (listener, url) = listen().await;
        let server = tokio::spawn(crowd(listener, Arc::default()));
        let client = own_pool(kube::Config::new(url), POOL_IDLE);
        let mut logs = Vec::new();
        for _ in 0..OPEN_REQUESTS {
            let log = http::Request::get("/api/v1/namespaces/a/pods/b/log?follow=true")
                .body(kube::client::Body::empty())
                .unwrap();
            logs.push(client.kube().send(log).await.unwrap());
        }
        let answered = tokio::time::timeout(PATIENCE, version(&client))
            .await
            .expect("the logs took every turn");
        assert_eq!(answered.unwrap(), "{}");
        drop(logs);
        server.abort();
    }

    #[tokio::test]
    async fn pods_and_replica_sets_come_without_who_wrote_their_fields() {
        use tokio::io::AsyncWriteExt as _;
        let (listener, url) = listen().await;
        let server = tokio::spawn(async move {
            let list = r#"{"metadata": {}, "items": [{"metadata": {"name": "web", "managedFields":
                [{"manager": "kubectl", "operation": "Apply"}]}}]}"#;
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    while request(&mut socket).await.is_some() {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
                            list.len()
                        );
                        socket.write_all((head + list).as_bytes()).await.unwrap();
                    }
                });
            }
        });
        let client = own_pool(kube::Config::new(url), POOL_IDLE);
        let read = client.namespace_workloads("shop").await.unwrap();
        assert_eq!(read.pods[0].metadata.managed_fields, None);
        assert_eq!(read.replica_sets[0].managed_fields, None);
        // The timeline reads who wrote a workload.
        assert!(read.deployments[0].metadata.managed_fields.is_some());
        server.abort();
    }

    #[test]
    fn a_log_that_is_followed_and_a_terminal_stay_open() {
        let stays = |uri: &str| stays_open(&http::Request::get(uri).body(()).unwrap());
        assert!(stays(
            "/api/v1/namespaces/a/pods/b/log?&follow=true&tailLines=10"
        ));
        assert!(!stays("/api/v1/pods?limit=500"));
        assert!(!stays("/api/v1/namespaces/a/pods/b/log?tailLines=10"));
        let exec = http::Request::get("/api/v1/namespaces/a/pods/b/exec?command=sh")
            .header(http::header::UPGRADE, "websocket")
            .body(())
            .unwrap();
        assert!(stays_open(&exec));
    }

    #[tokio::test]
    async fn an_idle_connection_is_closed() {
        let (listener, url) = listen().await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            request(&mut socket).await.unwrap();
            answer(&mut socket).await;
            // Kept alive until the pool lets it go.
            request(&mut socket).await.is_none()
        });
        let client = own_pool(
            kube::Config::new(url),
            std::time::Duration::from_millis(100),
        );
        assert_eq!(version(&client).await.unwrap(), "{}");
        let closed = tokio::time::timeout(PATIENCE, server)
            .await
            .expect("the idle connection was not closed")
            .unwrap();
        assert!(closed);
    }

    #[tokio::test]
    async fn an_api_server_that_stops_answering_times_out() {
        let (listener, url) = listen().await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            request(&mut socket).await;
            // Never answers.
            std::future::pending::<()>().await;
        });
        let mut config = kube::Config::new(url);
        config.read_timeout = Some(std::time::Duration::from_millis(100));
        let client = own_pool(config, POOL_IDLE);
        let answered = tokio::time::timeout(PATIENCE, version(&client))
            .await
            .expect("the request did not time out");
        assert!(answered.is_err());
        server.abort();
    }

    #[tokio::test]
    async fn a_cluster_call_past_its_deadline_reports_the_error_and_wait() {
        use crate::port::Cluster as _;
        let (listener, url) = listen().await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            request(&mut socket).await;
            std::future::pending::<()>().await;
        });
        let mut client = own_pool(kube::Config::new(url), POOL_IDLE);
        client.deadline = std::time::Duration::from_millis(100);
        let (result, calls) = tokio::time::timeout(PATIENCE, timing::measured(client.version()))
            .await
            .expect("the call outlived its deadline");
        let problem = result.unwrap_err().into_problem("the cluster");
        assert_eq!(problem.kind, zeabur_core::problem::Kind::Unavailable);
        assert!(
            problem
                .detail
                .contains("kube-apiserver did not answer within 100ms")
        );
        server.abort();
        assert!(
            calls.open >= client.deadline / 2,
            "the cancelled request reported only {:?} of the wait",
            calls.open
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_is_bound_per_page_not_in_total() {
        use crate::port::ClusterExt as _;
        let page_time = DEADLINE / 3 * 2;
        let server = tower::service_fn(
            move |request: http::Request<kube::client::Body>| async move {
                tokio::time::sleep(page_time).await;
                let query = request.uri().query().unwrap_or_default();
                let next = if query.contains("continue=b") {
                    ""
                } else if query.contains("continue=a") {
                    "b"
                } else {
                    "a"
                };
                let page = serde_json::json!({"metadata": {"continue": next}, "items": []});
                Ok::<_, std::convert::Infallible>(http::Response::new(kube::client::Body::from(
                    page.to_string().into_bytes(),
                )))
            },
        );
        let client = UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: DEADLINE,
        };
        let started = tokio::time::Instant::now();
        let pods = client.cluster_pods(100).await.unwrap();
        assert!(!pods.truncated);
        assert!(
            started.elapsed() > DEADLINE,
            "the whole list fits in one deadline"
        );
    }

    #[tokio::test]
    async fn a_reduced_list_follows_its_pages_and_stops_at_the_limit() {
        use crate::port::ClusterExt as _;
        #[derive(serde::Deserialize)]
        struct Named {
            metadata: k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
        }
        let server = tower::service_fn(|request: http::Request<kube::client::Body>| async move {
            assert_eq!(request.uri().path(), "/apis/keda.sh/v1alpha1/scaledjobs");
            let last = request
                .uri()
                .query()
                .is_some_and(|q| q.contains("continue=b"));
            let (next, names) = if last {
                ("", ["c", "d"])
            } else {
                ("b", ["a", "b"])
            };
            let items = names.map(|name| serde_json::json!({"metadata": {"name": name}}));
            let page = serde_json::json!({"metadata": {"continue": next}, "items": items});
            Ok::<_, std::convert::Infallible>(http::Response::new(kube::client::Body::from(
                page.to_string().into_bytes(),
            )))
        });
        let client = UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: DEADLINE,
        };
        let jobs = ResourceRef::new("keda.sh", "v1alpha1", "scaledjobs", "ScaledJob");
        let read = async |limit| {
            let read = client
                .list_reduced(&jobs, None, limit, |job: Named| job.metadata.name.unwrap())
                .await
                .unwrap()
                .unwrap();
            (read.items, read.truncated)
        };
        assert_eq!(
            read(10).await,
            (["a", "b", "c", "d"].map(str::to_owned).to_vec(), false)
        );
        assert_eq!(
            read(3).await,
            (["a", "b", "c"].map(str::to_owned).to_vec(), true)
        );
    }

    /// Answers a first page with `a`. The token of the second page has expired, which the `410`
    /// answers with `token` for the rest: `b`, whose list has no more pages.
    fn expiring(token: Option<&'static str>) -> UserClient {
        let server = tower::service_fn(
            move |request: http::Request<kube::client::Body>| async move {
                let query = request.uri().query().unwrap_or_default().to_owned();
                let object = |name: &str| {
                    serde_json::json!({"metadata": {"name": name, "managedFields":
                    [{"manager": "kubectl", "operation": "Apply"}]}})
                };
                let (status, body) = if query.contains("continue=rest") {
                    (
                        200,
                        serde_json::json!({"metadata": {}, "items": [object("b")]}),
                    )
                } else if query.contains("continue=") {
                    let metadata = serde_json::json!({"continue": token});
                    (
                        410,
                        serde_json::json!({"kind": "Status", "status": "Failure", "code": 410,
                    "reason": "Expired", "message": "too old", "metadata": metadata}),
                    )
                } else {
                    let metadata = serde_json::json!({"continue": "old"});
                    (
                        200,
                        serde_json::json!({"metadata": metadata, "items": [object("a")]}),
                    )
                };
                let body = kube::client::Body::from(body.to_string().into_bytes());
                let answer = http::Response::builder().status(status).body(body);
                Ok::<_, std::convert::Infallible>(answer.unwrap())
            },
        );
        UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: DEADLINE,
        }
    }

    #[tokio::test]
    async fn a_list_that_expires_halfway_is_read_to_its_end() {
        use k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};

        use crate::port::ClusterExt as _;
        let client = expiring(Some("rest"));
        let names = client
            .list_all_reduced(|d: Deployment| d.metadata.name.unwrap())
            .await
            .unwrap();
        assert_eq!(names, ["a", "b"]);
        let replica_sets = ResourceRef::of::<ReplicaSet>();
        let read = client.list_metadata(&replica_sets, None).await.unwrap();
        let read = read.unwrap();
        assert!(
            read.iter()
                .all(|metadata| metadata.managed_fields.is_none())
        );
        let names: Vec<_> = read.into_iter().filter_map(|m| m.name).collect();
        assert_eq!(names, ["a", "b"]);
    }

    /// What kube-apiserver answers for the metadata of a kind that has no object.
    #[tokio::test]
    async fn a_list_whose_items_are_null_is_empty() {
        use k8s_openapi::api::apps::v1::ReplicaSet;

        use crate::port::ClusterExt as _;
        let server = tower::service_fn(|_: http::Request<kube::client::Body>| async {
            let body = br#"{"metadata":{"resourceVersion":"1"},"items":null}"#;
            let body = kube::client::Body::from(body.to_vec());
            Ok::<_, std::convert::Infallible>(http::Response::new(body))
        });
        let client = UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: DEADLINE,
        };
        let replica_sets = ResourceRef::of::<ReplicaSet>();
        let read = client.list_metadata(&replica_sets, None);
        assert_eq!(read.await.unwrap(), Some(Vec::new()));
    }

    #[tokio::test]
    async fn a_list_that_expires_with_no_way_on_or_twice_is_an_error() {
        use k8s_openapi::api::apps::v1::ReplicaSet;

        use crate::port::ClusterExt as _;
        for token in [None, Some("older")] {
            let replica_sets = ResourceRef::of::<ReplicaSet>();
            let read = expiring(token).list_metadata(&replica_sets, None).await;
            assert!(
                matches!(&read, Err(ClusterError::Status(status)) if status.code == 410),
                "{read:?}"
            );
        }
    }

    fn token(token: &str) -> UserToken {
        UserToken::new(SecretString::from(token)).unwrap()
    }

    #[test]
    fn tokens_do_not_leak_through_debug() {
        let token = token("eyJhbGciOi.secret");
        assert!(!format!("{token:?}").contains("secret"));
        assert!(!format!("{:?}", token.authorization()).contains("secret"));
    }

    #[test]
    fn a_token_that_a_header_cannot_carry_is_refused() {
        assert!(matches!(
            UserToken::new(SecretString::from("a\nb")),
            Err(ConnectError::Token)
        ));
    }
}
