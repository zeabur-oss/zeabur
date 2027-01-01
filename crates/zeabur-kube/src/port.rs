//! What Zeabur reads from a cluster, as one person: the port and its value types.
//!
//! Everything here is read fresh on every call. Nothing is cached between requests: a cache
//! shared between people could show one person what only another may see, and a cache per person
//! would keep answering after their rights were taken away. kube-apiserver answers each request
//! with the person's current rights instead [k8s-authz].
//!
//! [k8s-authz]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use futures_util::Stream;
use futures_util::future::BoxFuture;
use json_patch::PatchOperation;
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolumeClaim, Pod, Secret, Service, Toleration,
};
use k8s_openapi::api::events::v1::Event;
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta, OwnerReference};
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port carries objects of any kind as on the wire"
)]
use kube::api::DynamicObject;
use kube::api::ListParams;
use kube::core::{Expression, Selector};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use zeabur_core::problem::{Denied, Problem, Status};
use zeabur_model::LocalObjectRef;
use zeabur_model::adapters::provenance::Tool;
use zeabur_model::http_route::HttpRoute;
pub use zeabur_model::kernel::object::ObjectTarget;
use zeabur_model::kernel::object::owned_by;
use zeabur_model::table::Table;

use crate::kind_schema::{GroupVersionKind, KindSchema};
use crate::objects::{AccessRules, ResourceRef, ServedResource};
use crate::wide::{RawPod, UNFINISHED, cluster_workload};

/// What a [`Cluster`] call answers: a boxed future, so the port can be a trait object
/// (`dyn Cluster`) and one router serves every implementation [boxfuture].
///
/// [boxfuture]: https://docs.rs/futures-util/latest/futures_util/future/type.BoxFuture.html
pub type Answer<'a, T> = BoxFuture<'a, Result<T, ClusterError>>;

/// Objects per page of a list that [`ClusterExt`] reads in pages.
const PAGE: u32 = 500;

/// The form kube-apiserver answers a list in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListForm {
    /// Whole objects.
    Object,
    /// Only their metadata (`PartialObjectMetadataList`).
    Metadata,
    /// The columns `kubectl get` prints, each row with its object's metadata.
    Table,
}

/// One LIST: a page of a collection ([`Cluster::list_page`]).
#[derive(Debug, Clone)]
pub struct ListRequest<'a> {
    pub(crate) resource: &'a ResourceRef,
    pub(crate) namespace: Option<&'a str>,
    pub(crate) form: ListForm,
    pub(crate) labels: Option<Selector>,
    /// All but the label selector, which is in `labels`.
    pub(crate) params: ListParams,
}

impl<'a> ListRequest<'a> {
    /// The objects of `resource` in `namespace` (every namespace, or a cluster-scoped kind, when
    /// `None`).
    #[must_use]
    pub fn new(resource: &'a ResourceRef, namespace: Option<&'a str>) -> Self {
        Self {
            resource,
            namespace,
            form: ListForm::Object,
            labels: None,
            params: ListParams::default(),
        }
    }

    /// Answered in `form`.
    #[must_use]
    pub fn form(self, form: ListForm) -> Self {
        Self { form, ..self }
    }

    /// Only the objects whose labels `selector` matches.
    #[must_use]
    pub fn labels(self, selector: impl Into<Selector>) -> Self {
        Self {
            labels: Some(selector.into()),
            ..self
        }
    }

    /// Only the objects the field selector `fields` matches.
    #[must_use]
    pub fn fields(self, fields: &str) -> Self {
        Self {
            params: self.params.fields(fields),
            ..self
        }
    }
}

/// Lines of a followed log, as they arrive.
pub type LogLines = Pin<Box<dyn Stream<Item = Result<String, ClusterError>> + Send>>;

/// A command run in a container ([`Cluster::exec`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecRequest {
    /// The container.
    pub container: String,
    /// The command and its arguments, run directly (no shell around it).
    pub command: Vec<String>,
}

/// The size of a terminal, in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

/// How a process run by [`Cluster::exec`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitStatus {
    /// It exited with this code (`0` for success).
    Exited(i32),
    /// The command is not in the image, as in a distroless image, which has no shell.
    CommandNotFound,
    /// The container runtime or the connection ended it, for this reason.
    Failed(String),
}

/// Changes the size of an [`ExecSession`]'s terminal.
pub type Resize = Box<dyn FnMut(TerminalSize) + Send>;

/// A process started by [`Cluster::exec`]. Dropping it ends the stream to the container.
pub struct ExecSession {
    /// The process's standard input.
    pub input: Pin<Box<dyn tokio::io::AsyncWrite + Send>>,
    /// What the terminal shows: standard output and standard error, merged by the TTY. It ends
    /// once the process has ended.
    pub output: Pin<Box<dyn tokio::io::AsyncRead + Send>>,
    /// Resizes the terminal.
    pub resize: Resize,
    /// Resolves when the process has ended.
    pub exit: Pin<Box<dyn Future<Output = ExitStatus> + Send>>,
}

impl std::fmt::Debug for ExecSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecSession").finish_non_exhaustive()
    }
}

/// A process started by [`Cluster::stream`]: standard input, output and error apart, without a
/// terminal. Dropping it ends the stream to the container.
pub struct ExecStream {
    /// The process's standard input; dropping it closes it.
    pub input: Pin<Box<dyn tokio::io::AsyncWrite + Send>>,
    /// Its standard output.
    pub output: Pin<Box<dyn tokio::io::AsyncRead + Send>>,
    /// Its standard error. Read it alongside `output`: the stream carries both, and one left
    /// unread can stall the other.
    pub error: Pin<Box<dyn tokio::io::AsyncRead + Send>>,
    /// Resolves when the process has ended.
    pub exit: Pin<Box<dyn Future<Output = ExitStatus> + Send>>,
}

impl std::fmt::Debug for ExecStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecStream").finish_non_exhaustive()
    }
}

/// The process owns the other end of stdin. Stop writing as soon as it exits.
pub(crate) async fn write_until_exit<E>(
    exit: impl Future<Output = ExitStatus>,
    write: impl Future<Output = Result<(), E>>,
) -> (ExitStatus, Result<(), E>) {
    tokio::pin!(exit);
    tokio::select! {
        biased;
        written = write => (exit.await, written),
        status = &mut exit => (status, Ok(())),
    }
}

/// What is kept of a process's standard error, for the message.
pub(crate) const MAX_ERROR: usize = 4096;

/// Reads [`ExecStream::error`] to its end and keeps its first 4096 bytes. A reader that stops
/// earlier can stall the output and the exit status.
pub async fn read_error(mut error: impl tokio::io::AsyncRead + Unpin) -> Vec<u8> {
    use tokio::io::AsyncReadExt as _;
    let mut kept = Vec::new();
    let mut buffer = vec![0_u8; 8 * 1024];
    while let Ok(n @ 1..) = error.read(&mut buffer).await {
        let room = MAX_ERROR.saturating_sub(kept.len());
        kept.extend_from_slice(buffer.get(..n.min(room)).unwrap_or_default());
    }
    kept
}

/// Reads from one cluster as one person. Implemented by [`crate::UserClient`] (kube-apiserver)
/// and `memory::MemoryCluster` (tests, behind the `memory` feature).
///
/// Every method returns an [`Answer`], so callers hold a `dyn Cluster`; the typed reads built on it
/// are in [`ClusterExt`].
pub trait Cluster: Send + Sync {
    /// Who the cluster says this person is.
    fn whoami(&self) -> Answer<'_, Identity>;

    /// Every object Zeabur projects in `namespace`. Kinds this person may not list are reported
    /// in [`NamespaceObjects::unreadable`]; if none can be listed, the call fails.
    fn namespace_objects<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects>;

    /// The workloads, ReplicaSets and pods of `namespace` only: what a project's health needs, in
    /// seven LISTs instead of fifteen. The other kinds are left empty and are not reported as
    /// unreadable; if none of these seven can be listed, the call fails.
    fn namespace_workloads<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects>;

    /// kube-apiserver's `gitVersion` (`/version`, readable by every authenticated person through
    /// the default `system:public-info-viewer` role).
    fn version(&self) -> Answer<'_, String>;

    /// The JSON Schema of `kind`, from kube-apiserver's OpenAPI v3 documents
    /// ([`crate::kind_schema`]); `None` when the cluster does not describe the kind.
    /// Every authenticated person may read it through the default `system:discovery` role; a
    /// cluster that removed that binding refuses it with `403`.
    fn kind_schema<'a>(&'a self, kind: &'a GroupVersionKind) -> Answer<'a, Option<KindSchema>>;

    /// The body of kube-apiserver's `/readyz?verbose`, one `[+]name ok` or `[-]name failed: …`
    /// line per check [k8s-health], whether the server is ready (`200`) or not (`500`). Every
    /// authenticated person may read it through the default `system:public-info-viewer` role;
    /// a cluster that removed that binding refuses it with `403`.
    ///
    /// [k8s-health]: https://kubernetes.io/docs/reference/using-api/health-checks/
    fn readyz(&self) -> Answer<'_, String>;

    /// The kubeconfig's name for the cluster the context uses, in local mode; `None` in the
    /// cluster and when the kubeconfig cannot be read for it. Kubernetes itself gives a cluster
    /// no name.
    fn kubeconfig_name(&self) -> Option<String>;

    /// A snapshot of a container's log.
    fn pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, String>;

    /// A container's log as it is written, until the stream is dropped.
    fn follow_pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, LogLines>;

    /// Runs a command in a container with a terminal (`pods/exec` over a WebSocket), as `kubectl
    /// exec -it` does: standard input, a TTY (which merges standard error into the output) and
    /// its size. The process's stream ends when it exits or the returned [`ExecSession`] is
    /// dropped.
    fn exec<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        request: &'a ExecRequest,
    ) -> Answer<'a, ExecSession>;

    /// Runs `command` in `container` without a terminal (`pods/exec` over a WebSocket, like
    /// `kubectl exec -i`), writes `input` to its standard input, closes it, and waits for the
    /// process to end. What it writes is discarded: `input` reaches the process through the
    /// stream alone, never through its command line, environment or any object.
    fn run<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
        input: &'a [u8],
    ) -> Answer<'a, ExitStatus>;

    /// Runs `command` in `container` without a terminal (`pods/exec` over a WebSocket), with
    /// standard input, output and error each its own stream, as `kubectl cp` runs `tar`
    /// [kubectl-cp]. The command is an argument vector run directly, never through a shell.
    ///
    /// [kubectl-cp]: https://kubernetes.io/docs/reference/kubectl/generated/kubectl_cp/
    fn stream<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
    ) -> Answer<'a, ExecStream>;

    /// A connection to `port` of `pod` through kube-apiserver (`pods/portforward` over a
    /// WebSocket), as `kubectl port-forward` opens one with the person's rights. It ends when
    /// either side closes it.
    fn port_forward<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        port: u16,
    ) -> Answer<'a, tokio::io::DuplexStream>;

    /// A Secret's values. Only on an explicit request from the person; never cached or logged.
    fn reveal_secret<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> Answer<'a, BTreeMap<String, Vec<u8>>> {
        Box::pin(async move { Ok(self.reveal_versioned_secret(namespace, name).await?.values) })
    }

    /// The values and version from the same explicit Secret read.
    fn reveal_versioned_secret<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> Answer<'a, RevealedSecret>;

    /// One LIST, as kube-apiserver answers it: a refusal and a kind it does not serve (`404`) are
    /// errors. The deadline is that of one page. A page whose token has expired goes on with the
    /// token of the `410`: the rest of the objects as they are now, so none is given twice
    /// [k8s-list-options]. [`ClusterExt`] has the typed reads and those of every page.
    ///
    /// [k8s-list-options]: https://github.com/kubernetes/apimachinery/blob/master/pkg/apis/meta/v1/types.go
    fn list_page<'a>(&'a self, request: &'a ListRequest<'a>) -> Answer<'a, RawList>;

    /// Whether kube-apiserver serves `group_version` (`apps/v1`, `v1`): `Some(false)` when it does
    /// not (not installed), `None` when discovery itself is refused. See [`crate::objects`].
    fn serves<'a>(&'a self, group_version: &'a str) -> Answer<'a, Option<bool>>;

    /// Every resource the cluster serves, in its preferred version, from discovery.
    fn served_resources(&self) -> Answer<'_, Vec<ServedResource>>;

    /// What the person may do in `namespace`, from one `SelfSubjectRulesReview`; read only through
    /// [`AccessRules::read_only`]. See [`crate::objects`].
    fn access_rules<'a>(&'a self, namespace: &'a str) -> Answer<'a, AccessRules>;

    /// Whether kube-apiserver's authorizers allow the person `request`, from one
    /// `SelfSubjectAccessReview` [k8s-authz]. Admission is not asked: a request this allows can
    /// still be refused by a quota or a policy, which is how a `403` from admission is told from
    /// one for missing rights.
    ///
    /// [k8s-authz]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/#checking-api-access
    fn review_access<'a>(&'a self, request: &'a Denied) -> Answer<'a, bool>;

    /// Whether kube-apiserver's authorizers allow `who` `request`, from one `SubjectAccessReview`,
    /// which the person needs the right to create. `who` has to name every group the
    /// authenticator would give: the review does not add them.
    fn review_access_of<'a>(&'a self, who: &'a Identity, request: &'a Denied) -> Answer<'a, bool>;

    /// One object of `resource`; `None` when its API is not installed, a `404` error when the
    /// object does not exist ([`ClusterExt::find_object`] makes that `None` too). A Secret's
    /// values are hidden ([`crate::objects`]). `resource.kind` may be empty.
    ///
    /// Edge: `resource` is any kind the cluster serves.
    #[expect(
        clippy::disallowed_types,
        reason = "`resource` is any kind the cluster serves"
    )]
    fn get_object<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
    ) -> Answer<'a, Option<DynamicObject>>;

    // ── Writes ───────────────────────────────────────────────────────────────────────────────
    // Each write is one request as the person; kube-apiserver authorises it with their rights.

    /// Sends one change to one object (see [`WriteRequest`]) and returns its new
    /// `resourceVersion`.
    fn write<'a>(&'a self, request: &'a WriteRequest) -> Answer<'a, Written>;

    /// A token for ServiceAccount `name` in `namespace`, from a `TokenRequest` (`create` of
    /// `serviceaccounts/token`) for the API server's own audience, valid for `seconds` or less
    /// [k8s-token-request]. kube-apiserver may shorten it
    /// (`--service-account-max-token-expiration`), so [`IssuedToken::expires_at`] is the expiry it
    /// answered.
    ///
    /// [k8s-token-request]: https://kubernetes.io/docs/reference/kubernetes-api/authentication-resources/token-request-v1/
    fn request_token<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
        seconds: i64,
    ) -> Answer<'a, IssuedToken>;

    // ── Reads through the service proxy ──────────────────────────────────────────────────────

    /// `GET path_and_query` of `service` through kube-apiserver's service proxy [k8s-proxy], as the
    /// person: it needs `get` on `services/proxy` for that Service. The answer is the Service's own
    /// body, of no kind Zeabur knows (the metrics store's JSON, the log store's JSON lines): an
    /// edge, which the caller decodes. `path_and_query` is Zeabur's own (it starts with `/` and
    /// is already encoded), never a person's.
    ///
    /// The Service cannot tell people apart, as kube-apiserver removes `Authorization` and the
    /// impersonation headers before proxying [k8s-authn-filter].
    ///
    /// [k8s-proxy]: https://kubernetes.io/docs/tasks/access-application-cluster/access-cluster-services/#manually-constructing-apiserver-proxy-urls
    /// [k8s-authn-filter]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/filters/authentication.go
    fn proxy_get<'a>(
        &'a self,
        service: &'a ServicePort,
        path_and_query: &'a str,
    ) -> Answer<'a, String>;
}

/// The typed reads built on [`Cluster`], for every implementation and for `dyn Cluster`.
pub trait ClusterExt: Cluster {
    /// `read`, with `None` when it failed because the API of `resource` is not installed: a `404`,
    /// or a refusal when discovery does not name the API ([`crate::objects`]).
    fn installed<T: Send>(
        &self,
        resource: &ResourceRef,
        read: Result<T, ClusterError>,
    ) -> impl Future<Output = Result<Option<T>, ClusterError>> + Send {
        async move {
            match read {
                Err(error) if error.is_not_found() => Ok(None),
                Err(error) if error.is_refused() => {
                    let served = self.serves(&resource.api_version()).await?;
                    if served == Some(false) {
                        Ok(None)
                    } else {
                        Err(error)
                    }
                }
                read => read.map(Some),
            }
        }
    }

    /// The objects `request` names, page by page until the end or until `limit`, each decoded as
    /// `T` and reduced by `keep` before the next: `T` needs only the fields that `keep` reads, and
    /// a large cluster costs the memory of one page.
    fn list_pages<T: DeserializeOwned, K: Send>(
        &self,
        mut request: ListRequest<'_>,
        limit: usize,
        mut keep: impl FnMut(T) -> K + Send,
    ) -> impl Future<Output = Result<Reduced<K>, ClusterError>> + Send {
        async move {
            request.params.limit = Some(PAGE);
            let mut items = Vec::new();
            loop {
                let page = self.list_page(&request).await?;
                let Page {
                    metadata,
                    items: objects,
                } = page.page::<&RawValue>()?;
                for object in objects.into_iter().flatten() {
                    // The last page can hold more than the limit.
                    if items.len() == limit {
                        return Ok(Reduced {
                            items,
                            truncated: true,
                        });
                    }
                    items.push(keep(page.decode(object)?));
                }
                let next = metadata.next.filter(|token| !token.is_empty());
                if next.is_none() || items.len() == limit {
                    let truncated = next.is_some();
                    return Ok(Reduced { items, truncated });
                }
                request.params.continue_token = next;
            }
        }
    }

    /// [`ClusterExt::list_pages`] of `resource` in `namespace`; `None` when its API is not
    /// installed.
    fn list_reduced<T: DeserializeOwned, K: Send>(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
        limit: usize,
        keep: impl FnMut(T) -> K + Send,
    ) -> impl Future<Output = Result<Option<Reduced<K>>, ClusterError>> + Send {
        async move {
            let request = ListRequest::new(resource, namespace);
            let read = self.list_pages(request, limit, keep).await;
            self.installed(resource, read).await
        }
    }

    /// [`ClusterExt::list_reduced`] for every object of the built-in kind `T`, of every namespace.
    fn list_all_reduced<T, K: Send>(
        &self,
        keep: impl FnMut(T) -> K + Send,
    ) -> impl Future<Output = Result<Vec<K>, ClusterError>> + Send
    where
        T: k8s_openapi::Resource + DeserializeOwned,
    {
        async move {
            let resource = ResourceRef::of::<T>();
            let read = self.list_reduced(&resource, None, usize::MAX, keep).await?;
            Ok(read.map_or_default(|read| read.items))
        }
    }

    /// Every object of the built-in kind `K` in `namespace` (every namespace, or a
    /// cluster-scoped kind, when `None`), decoded once from the bytes kube-apiserver sent. A
    /// refusal is an error, and discovery is not asked.
    fn list<K>(
        &self,
        namespace: Option<&str>,
    ) -> impl Future<Output = Result<Vec<K>, ClusterError>> + Send
    where
        K: k8s_openapi::Resource + DeserializeOwned,
    {
        let resource = ResourceRef::of::<K>();
        async move {
            let request = ListRequest::new(&resource, namespace);
            self.list_page(&request).await?.typed()
        }
    }

    /// As [`ClusterExt::list`], only the objects `selector` matches, chosen by kube-apiserver.
    fn list_selected<K>(
        &self,
        namespace: Option<&str>,
        selector: &LabelSelector,
    ) -> impl Future<Output = Result<Vec<K>, ClusterError>> + Send
    where
        K: k8s_openapi::Resource + DeserializeOwned,
    {
        let resource = ResourceRef::of::<K>();
        async move {
            let selector = Selector::try_from(selector.clone())
                .map_err(|e| ClusterError::Decode(e.to_string()))?;
            let request = ListRequest::new(&resource, namespace).labels(selector);
            self.list_page(&request).await?.typed()
        }
    }

    /// The objects of a built-in kind as [`DynamicObject`]s, read as [`ClusterExt::list`] does.
    ///
    /// Edge: for a caller that reads each object alone, so one that does not read is named.
    #[expect(
        clippy::disallowed_types,
        reason = "for a caller that reads each object alone, so one that does not read is named"
    )]
    fn list_kind(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> impl Future<Output = Result<Vec<DynamicObject>, ClusterError>> + Send {
        async move {
            let request = ListRequest::new(resource, namespace);
            self.list_page(&request).await?.objects()
        }
    }

    /// The objects of `resource` in `namespace` (every namespace when `None`); `None` when its
    /// API is not installed. A Secret's values are hidden ([`crate::objects`]).
    ///
    /// Edge: `resource` is any kind the cluster serves.
    #[expect(
        clippy::disallowed_types,
        reason = "`resource` is any kind the cluster serves"
    )]
    fn list_objects(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> impl Future<Output = Result<Option<Vec<DynamicObject>>, ClusterError>> + Send {
        async move {
            let read = self.list_kind(resource, namespace).await;
            self.installed(resource, read).await
        }
    }

    /// The objects of `resource` in `namespace` (every namespace when `None`) as kube-apiserver's
    /// Table rendering, the columns `kubectl get` prints; `None` when its API is not installed.
    fn list_table(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> impl Future<Output = Result<Option<Table>, ClusterError>> + Send {
        async move {
            let request = ListRequest::new(resource, namespace).form(ListForm::Table);
            let read = self.list_page(&request).await;
            let read = read.and_then(|list| list.table());
            self.installed(resource, read).await
        }
    }

    /// Only the metadata of the objects of `resource` in `namespace` (every namespace when
    /// `None`), read in pages and without `managedFields`; `None` when its API is not installed.
    fn list_metadata(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> impl Future<Output = Result<Option<Vec<ObjectMeta>>, ClusterError>> + Send {
        async move {
            let request = ListRequest::new(resource, namespace).form(ListForm::Metadata);
            let keep = |object: OnlyMetadata| ObjectMeta {
                managed_fields: None,
                ..object.metadata
            };
            let read = self.list_pages(request, usize::MAX, keep).await;
            self.installed(resource, read.map(|read| read.items)).await
        }
    }

    /// Only metadata of objects named `name`, `managedFields` included, across namespaces when none
    /// is given.
    fn named_metadata(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
        name: &str,
    ) -> impl Future<Output = Result<Vec<ObjectMeta>, ClusterError>> + Send {
        async move {
            crate::names::name(name)?;
            let request = ListRequest::new(resource, namespace)
                .form(ListForm::Metadata)
                .fields(&format!("metadata.name={name}"));
            self.list_page(&request).await?.metadata()
        }
    }

    /// The metadata of the objects of a resource discovery has just named, `None` on a `404`: no
    /// discovery check, and answered from kube-apiserver's watch cache when it can be (possibly
    /// slightly behind). See [`crate::objects`].
    fn list_served_metadata(
        &self,
        resource: &ResourceRef,
        namespace: &str,
    ) -> impl Future<Output = Result<Option<Vec<ObjectMeta>>, ClusterError>> + Send {
        async move {
            let mut request = ListRequest::new(resource, Some(namespace)).form(ListForm::Metadata);
            request.params = request.params.match_any();
            match self.list_page(&request).await {
                Err(error) if error.is_not_found() => Ok(None),
                read => read?.metadata().map(Some),
            }
        }
    }

    /// Only the metadata of the objects of a built-in kind in `namespace` (every namespace when
    /// `None`) that carry the label `key` with `value`: no discovery check, and a refusal is an
    /// error.
    fn list_labelled(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
        key: &str,
        value: &str,
    ) -> impl Future<Output = Result<Vec<ObjectMeta>, ClusterError>> + Send {
        async move {
            let request = ListRequest::new(resource, namespace)
                .form(ListForm::Metadata)
                .labels(Expression::Equal(key.to_owned(), value.to_owned()));
            self.list_page(&request).await?.metadata()
        }
    }

    /// The pods of every namespace that are not finished (`status.phase` neither `Succeeded` nor
    /// `Failed`, the selection `kubectl describe node` makes), stopping after `limit`. Decoded
    /// into [`ClusterPod`], only what resource sums need, so a large cluster costs little memory.
    fn cluster_pods(
        &self,
        limit: usize,
    ) -> impl Future<Output = Result<ClusterPods, ClusterError>> + Send {
        async move {
            let pods = ResourceRef::of::<Pod>();
            let request = ListRequest::new(&pods, None).fields(UNFINISHED);
            let read = self
                .list_pages(request, limit, |pod: RawPod| ClusterPod::from(pod))
                .await?;
            Ok(ClusterPods {
                pods: read.items,
                truncated: read.truncated,
            })
        }
    }

    /// The unfinished pods bound to the node `node`, every namespace, without `managedFields`,
    /// with the field selector `spec.nodeName` that `kubectl drain` uses. A node runs at most its
    /// allocatable `pods`, so the list is short.
    fn node_pods(&self, node: &str) -> impl Future<Output = Result<Vec<Pod>, ClusterError>> + Send {
        async move {
            if !zeabur_model::kernel::dns::is_dns_subdomain(node) {
                return Err(ClusterError::InvalidName(format!(
                    "{node:?} is not a node name"
                )));
            }
            let pods = ResourceRef::of::<Pod>();
            let request =
                ListRequest::new(&pods, None).fields(&format!("spec.nodeName={node},{UNFINISHED}"));
            let keep = |mut pod: Pod| {
                pod.metadata.managed_fields = None;
                pod
            };
            Ok(self.list_pages(request, usize::MAX, keep).await?.items)
        }
    }

    /// The objects of `resource`, a kind of workload, in every namespace, stopping after `limit`;
    /// `None` when its API is not installed. Decoded into [`ClusterWorkload`], only what says
    /// where its pods may run, so a large cluster costs little memory.
    #[expect(
        clippy::disallowed_types,
        reason = "the kinds listed belong to several APIs"
    )]
    fn cluster_workloads(
        &self,
        resource: &ResourceRef,
        limit: usize,
    ) -> impl Future<Output = Result<Option<ClusterWorkloads>, ClusterError>> + Send {
        async move {
            let keep = |o: DynamicObject| cluster_workload(resource, o.metadata, &o.data);
            let read = self.list_reduced(resource, None, limit, keep).await?;
            Ok(read.map(|read| ClusterWorkloads {
                workloads: read.items,
                truncated: read.truncated,
            }))
        }
    }

    /// Events of every namespace, without `managedFields`, stopping after `limit`.
    fn cluster_events(
        &self,
        limit: usize,
    ) -> impl Future<Output = Result<ClusterEvents, ClusterError>> + Send {
        async move {
            let events = ResourceRef::of::<Event>();
            let keep = |mut event: Event| {
                event.metadata.managed_fields = None;
                event
            };
            let read = self
                .list_pages(ListRequest::new(&events, None), limit, keep)
                .await?;
            Ok(ClusterEvents {
                events: read.items,
                truncated: read.truncated,
            })
        }
    }

    /// [`Cluster::get_object`], with an object that does not exist as `None`.
    ///
    /// Edge: `resource` is any kind the cluster serves.
    #[expect(
        clippy::disallowed_types,
        reason = "`resource` is any kind the cluster serves"
    )]
    fn find_object(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
        name: &str,
    ) -> impl Future<Output = Result<Option<DynamicObject>, ClusterError>> + Send {
        async move {
            match self.get_object(resource, namespace, name).await {
                Err(error) if error.is_not_found() => Ok(None),
                other => other,
            }
        }
    }

    /// One object of the built-in kind `K`, decoded; `None` when it does not exist. A Secret's
    /// values are hidden ([`crate::objects`]).
    fn find<K>(
        &self,
        namespace: Option<&str>,
        name: &str,
    ) -> impl Future<Output = Result<Option<K>, ClusterError>> + Send
    where
        K: k8s_openapi::Resource + DeserializeOwned,
    {
        let resource = ResourceRef::of::<K>();
        async move {
            let Some(object) = self.find_object(&resource, namespace, name).await? else {
                return Ok(None);
            };
            serde_json::to_value(object)
                .and_then(serde_json::from_value)
                .map(Some)
                .map_err(|e| ClusterError::Decode(e.to_string()))
        }
    }

    /// The Gateway API `Gateway` objects of every namespace, which a new `HTTPRoute` can attach
    /// to, sorted; empty when the API is not installed, `None` when the person may not list
    /// them.
    fn gateways(
        &self,
    ) -> impl Future<Output = Result<Option<Vec<GatewayRef>>, ClusterError>> + Send {
        async move {
            let resource =
                ResourceRef::new("gateway.networking.k8s.io", "v1", "gateways", "Gateway");
            match self.list_metadata(&resource, None).await {
                Ok(listed) => {
                    let mut gateways: Vec<GatewayRef> = listed
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|metadata| {
                            Some(GatewayRef {
                                namespace: metadata.namespace?,
                                name: metadata.name?,
                            })
                        })
                        .collect();
                    gateways.sort();
                    Ok(Some(gateways))
                }
                Err(error) if error.is_refused() => Ok(None),
                Err(error) => Err(error),
            }
        }
    }
}

impl<C: Cluster + ?Sized> ClusterExt for C {}

/// The answer to a LIST as kube-apiserver sent it, decoded when it is read.
///
/// Decoding straight from these bytes into the type a caller wants keeps each object from being
/// parsed into an intermediate tree first. Secrets are decoded without their values
/// ([`crate::objects`]).
#[derive(Debug, Clone)]
pub struct RawList {
    secrets: bool,
    pub(crate) body: Vec<u8>,
}

impl RawList {
    /// The body of a LIST of `resource`.
    #[must_use]
    pub fn new(resource: &ResourceRef, body: Vec<u8>) -> Self {
        Self {
            secrets: resource.is_secret(),
            body,
        }
    }

    /// The objects as [`DynamicObject`]s.
    ///
    /// Edge: the list is of any kind.
    ///
    /// # Errors
    /// [`ClusterError::Decode`] when the body is not a list of objects.
    #[expect(clippy::disallowed_types, reason = "the list is of any kind")]
    pub fn objects(&self) -> Result<Vec<DynamicObject>, ClusterError> {
        self.typed()
    }

    /// The objects as `K`.
    ///
    /// # Errors
    /// [`ClusterError::Decode`] when the body is not a list of `K`.
    pub fn typed<K: DeserializeOwned>(&self) -> Result<Vec<K>, ClusterError> {
        if self.secrets {
            let objects = self.page::<&RawValue>()?.items.into_iter().flatten();
            return objects.map(|object| self.decode(object)).collect();
        }
        Ok(self.page()?.items.unwrap_or_default())
    }

    /// The metadata of the objects, of a list of any form but [`ListForm::Table`].
    pub(crate) fn metadata(&self) -> Result<Vec<ObjectMeta>, ClusterError> {
        let objects = self.typed::<OnlyMetadata>()?;
        Ok(objects.into_iter().map(|object| object.metadata).collect())
    }

    /// The list as a Table, when it was asked for as [`ListForm::Table`].
    fn table(&self) -> Result<Table, ClusterError> {
        crate::objects::parse_table(&self.body)
    }

    fn page<'a, T: Deserialize<'a>>(&'a self) -> Result<Page<T>, ClusterError> {
        serde_json::from_slice(&self.body).map_err(|e| ClusterError::Decode(e.to_string()))
    }

    /// One object of the list, a Secret without its values.
    fn decode<T: DeserializeOwned>(&self, object: &RawValue) -> Result<T, ClusterError> {
        if self.secrets {
            let secret = crate::secrets::one(object.get().as_bytes())?;
            serde_json::to_value(secret).and_then(serde_json::from_value)
        } else {
            serde_json::from_str(object.get())
        }
        .map_err(|e| ClusterError::Decode(e.to_string()))
    }
}

/// One page of a list.
#[derive(Deserialize)]
struct Page<T> {
    #[serde(default)]
    metadata: PageMeta,
    /// `null` in an empty list of metadata.
    items: Option<Vec<T>>,
}

#[derive(Deserialize, Default)]
struct PageMeta {
    #[serde(default, rename = "continue")]
    next: Option<String>,
}

#[derive(Deserialize)]
struct OnlyMetadata {
    #[serde(default)]
    metadata: ObjectMeta,
}

/// A port of a Service, as the service proxy names it: `namespace/name:port`, the port by number
/// or by name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServicePort {
    /// The Service's namespace.
    pub namespace: String,
    /// The Service's name.
    pub name: String,
    /// The port's number or name.
    pub port: String,
}

impl std::fmt::Display for ServicePort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}:{}", self.namespace, self.name, self.port)
    }
}

/// The pods of the whole cluster, as far as they were read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClusterPods {
    /// The pods read.
    pub pods: Vec<ClusterPod>,
    /// `true` when the limit stopped the read before the last page.
    pub truncated: bool,
}

/// A pod, reduced to what node capacity needs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClusterPod {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// The node it is bound to (`spec.nodeName`); `None` while it waits to be scheduled.
    pub node_name: Option<String>,
    /// `status.phase`.
    pub phase: Option<String>,
    /// Its regular containers.
    pub containers: Vec<ContainerResources>,
    /// Its init containers, in order; sidecars are marked.
    pub init_containers: Vec<ContainerResources>,
    /// `spec.overhead` (the `RuntimeClass`'s fixed cost per pod), as quantities.
    pub overhead: BTreeMap<String, String>,
    /// Pod-level `spec.resources`, which replace the containers' sum for the resources they name.
    pub pod_resources: Option<ContainerResources>,
    /// The workload it runs for; `None` for a pod nothing recreates.
    pub workload: Option<PodWorkload>,
    /// A mirror pod: the kubelet's copy of a static pod (annotation
    /// `kubernetes.io/config.mirror`).
    pub mirror: bool,
    /// Its `Ready` condition is `True`.
    pub ready: bool,
    /// Being deleted (`metadata.deletionTimestamp` is set).
    pub terminating: bool,
    /// The `PersistentVolumeClaim`s its volumes name.
    pub claims: Vec<String>,
}

/// The workloads of one kind, as far as they were read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClusterWorkloads {
    /// The workloads read.
    pub workloads: Vec<ClusterWorkload>,
    /// `true` when the limit stopped the read before the last page.
    pub truncated: bool,
}

/// A workload, reduced to where its pods may run and who else writes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClusterWorkload {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// Its controller, such as the database a `StatefulSet` belongs to.
    pub owner: Option<LocalObjectRef>,
    /// The deployment tool that manages it.
    pub tool: Option<Tool>,
    /// The tolerations of its pods: one list, or one for each part of a database that
    /// runs pods of its own ([`toleration_lists`]).
    ///
    /// [`toleration_lists`]: zeabur_model::tolerations::toleration_lists
    pub tolerations: Vec<Vec<Toleration>>,
    /// The `PersistentVolumeClaim`s its pod template names.
    pub claims: Vec<String>,
    /// The names of a `StatefulSet`'s claim templates. Each replica has a claim of each.
    pub claim_templates: Vec<String>,
    /// The number of a `StatefulSet`'s first replica.
    pub first_ordinal: u64,
    /// The replicas it asks for; 0 when its kind has none.
    pub replicas: u64,
}

/// The workload a pod runs for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodWorkload {
    /// The pod's controller, or the Deployment behind its `ReplicaSet`.
    pub object: LocalObjectRef,
    /// The ReplicaSet between a Deployment and the pod. Its events are about the Deployment.
    pub replica_set: Option<String>,
}

impl PodWorkload {
    /// The workload of the object with `labels` that `controller` controls.
    ///
    /// A `ReplicaSet` of a Deployment is named `<deployment>-<hash>`, with the hash also in the
    /// `pod-template-hash` label of the `ReplicaSet` and its pods [deployment].
    ///
    /// [deployment]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#pod-template-hash-label
    #[must_use]
    pub fn of(controller: &OwnerReference, labels: Option<&BTreeMap<String, String>>) -> Self {
        let deployment = labels
            .and_then(|labels| labels.get("pod-template-hash"))
            .filter(|_| owned_by::<ReplicaSet>(controller))
            .and_then(|hash| controller.name.strip_suffix(hash)?.strip_suffix('-'));
        Self {
            object: deployment.map_or_else(
                || LocalObjectRef::of_owner(controller),
                LocalObjectRef::of::<Deployment>,
            ),
            replica_set: deployment.map(|_| controller.name.clone()),
        }
    }
}

/// The requests and limits of one container, as Kubernetes quantities (`250m`, `512Mi`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContainerResources {
    /// Empty for pod-level resources.
    pub name: String,
    /// `resources.requests`.
    pub requests: BTreeMap<String, String>,
    /// `resources.limits`.
    pub limits: BTreeMap<String, String>,
    /// An init container with `restartPolicy: Always`: a sidecar, which keeps running beside the
    /// regular containers.
    pub sidecar: bool,
}

/// The objects of a list, reduced to what their reader needs, as far as they were read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reduced<K> {
    /// The objects read.
    pub items: Vec<K>,
    /// `true` when the limit stopped the read before the last page.
    pub truncated: bool,
}

impl<K> Default for Reduced<K> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            truncated: false,
        }
    }
}

/// When an event last happened. Events written through the core/v1 API have no `series` or
/// `eventTime`; their times are in the deprecated fields.
#[must_use]
pub fn last_seen(event: &Event) -> Option<k8s_openapi::jiff::Timestamp> {
    event
        .series
        .as_ref()
        .map(|s| s.last_observed_time.0)
        .or_else(|| event.deprecated_last_timestamp.as_ref().map(|t| t.0))
        .or_else(|| event.event_time.as_ref().map(|t| t.0))
}

/// Events of the whole cluster, as far as they were read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClusterEvents {
    /// The events read, in no particular order.
    pub events: Vec<Event>,
    /// `true` when the limit stopped the read before the last page.
    pub truncated: bool,
}

// ── Writes ───────────────────────────────────────────────────────────────────────────────────

/// The field manager every Zeabur write names (`fieldManager`), so `managedFields` tells its
/// edits apart [k8s-field-manager].
///
/// [k8s-field-manager]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
pub use zeabur_core::names::FIELD_MANAGER;

/// How a write changes its object.
///
/// Edge: each body is the JSON that goes on the wire, an object of any kind or a patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteBody {
    /// A new object, `apiVersion`, `kind` and `metadata` included, created with `POST` to its
    /// collection; refused (`409 AlreadyExists`) when one of that name exists.
    Create(WireJson),
    /// A new object, created by a server-side apply as another field manager; refused
    /// (`409 Conflict`) when one of that name exists.
    ///
    /// A `POST` would be recorded as the manager's `Update`, which a later apply by the same
    /// manager conflicts with. The apply names [`WriteBody::NO_OBJECT_VERSION`] as its
    /// `resourceVersion`: kube-apiserver compares that only with an object that exists, so it
    /// creates a missing one and refuses any other [k8s-store-update].
    ///
    /// [k8s-store-update]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/registry/generic/registry/store.go#L662-L737
    CreateAs {
        /// The field manager.
        field_manager: &'static str,
        /// The object, `apiVersion`, `kind` and `metadata` included.
        object: WireJson,
    },
    /// An RFC 6902 JSON Patch [rfc6902]; its `test` operations make it
    /// all-or-nothing against what was read.
    ///
    /// [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902
    JsonPatch(Vec<PatchOperation>),
    /// An RFC 7386 JSON Merge Patch [rfc7386]: the fields it names are set, a `null` removes one,
    /// and nothing is tested against what was read.
    ///
    /// [rfc7386]: https://www.rfc-editor.org/rfc/rfc7386
    MergePatch(WireJson),
    /// A server-side apply of the whole object [k8s-ssa], `apiVersion`, `kind` and `metadata`
    /// included: it creates the object or sets the fields it names, and kube-apiserver records
    /// them as Zeabur's. Never forced, so a field another manager owns fails the write with
    /// `409 Conflict` and names that manager.
    ///
    /// [k8s-ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/
    Apply(WireJson),
    /// A server-side apply as [`WriteBody::Apply`], as another field manager. A later apply by
    /// one manager removes only the fields it owns, so an apply as Zeabur that leaves out a field
    /// keeps the field this manager wrote [k8s-ssa-managers].
    ///
    /// [k8s-ssa-managers]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
    ApplyAs {
        /// The field manager.
        field_manager: &'static str,
        /// The object.
        object: WireJson,
        /// Send `force=true`: a field that another manager owns with another value becomes this
        /// manager's, and the write does not fail with `409 Conflict` [k8s-ssa-conflicts].
        ///
        /// [k8s-ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
        force: bool,
    },
    /// An RFC 6902 JSON Patch of a Pod's `ephemeralcontainers` subresource
    /// [k8s-ephemeral]: kube-apiserver keeps only the change to `spec.ephemeralContainers` and
    /// refuses one that changes or removes a container already there. RBAC sees a `patch` of
    /// `pods/ephemeralcontainers`.
    ///
    /// [k8s-ephemeral]: https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/
    EphemeralContainers(Vec<PatchOperation>),
    /// A deletion, `DELETE` of the object with background propagation and these
    /// [`Preconditions`]; refused (`409 Conflict`) when the object no longer meets them.
    Delete(Preconditions),
}

impl WriteBody {
    /// A `resourceVersion` that no object has. It is a revision of etcd, which starts at 1
    /// before the first write [etcd-revision].
    ///
    /// [etcd-revision]: https://etcd.io/docs/v3.6/learning/data_model/
    pub const NO_OBJECT_VERSION: &str = "1";
}

/// What a deletion requires of the object, as `DeleteOptions.preconditions` names it
/// [k8s-delete-options]: kube-apiserver refuses the deletion with `409 Conflict` when one does
/// not hold.
///
/// [k8s-delete-options]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Preconditions {
    /// The object's `metadata.uid`: the object read, not another of the same name since.
    pub uid: Option<String>,
    /// The object's `metadata.resourceVersion`: unchanged since it was read.
    pub resource_version: Option<String>,
    /// `gracePeriodSeconds`: how long a pod's containers may take to stop; its own
    /// `terminationGracePeriodSeconds` when `None`, at once when `0`.
    pub grace_period_seconds: Option<u32>,
    /// `propagationPolicy: Foreground`: the object stays until the dependents that block its
    /// deletion are gone. In the background when `false`.
    pub foreground: bool,
}

/// One write to one object.
#[derive(Clone, PartialEq, Eq)]
pub struct WriteRequest {
    /// The object.
    pub target: ObjectTarget,
    /// The change.
    pub body: WriteBody,
    /// Validate and run admission without persisting (`dryRun=All`) [k8s-dry-run].
    ///
    /// [k8s-dry-run]: https://kubernetes.io/docs/reference/using-api/api-concepts/#dry-run
    pub dry_run: bool,
}

impl std::fmt::Debug for WriteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("WriteRequest");
        out.field("target", &self.target)
            .field("dry_run", &self.dry_run);
        if self.target.resource.is_secret() {
            out.finish_non_exhaustive()
        } else {
            out.field("body", &self.body).finish()
        }
    }
}

/// A token kube-apiserver issued ([`Cluster::request_token`]). Shown once; never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedToken {
    /// `status.token`.
    pub token: String,
    /// `status.expirationTimestamp`.
    pub expires_at: k8s_openapi::jiff::Timestamp,
}

impl std::fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedToken")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// What a write left behind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Written {
    /// The object's `resourceVersion` after the write.
    pub resource_version: Option<String>,
    /// The object's `metadata.generation` after the write, for the kinds that keep one.
    pub generation: Option<i64>,
    /// The object's `metadata.uid` after the write.
    pub uid: Option<String>,
    /// The object as kube-apiserver answered, with its defaults and admission's changes; `None`
    /// for a delete. A Secret has its keys and no values, as [`crate::objects`] reads one.
    ///
    /// Edge: the object is of any kind.
    pub object: Option<WireJson>,
    /// The text of each `Warning` header of the answer, a dry run's too: what Pod Security
    /// admission, a deprecated API or a `ValidatingAdmissionPolicy` says about a write it allows.
    pub warnings: Vec<String>,
}

pub use zeabur_core::names::GatewayRef;

#[expect(
    clippy::disallowed_types,
    reason = "a write body or its answer is JSON of any kind on the wire"
)]
type WireJson = serde_json::Value;

/// The person, as the cluster sees them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Identity {
    /// User name.
    pub username: String,
    /// Groups.
    pub groups: Vec<String>,
    /// What the authenticator added, such as the display name.
    pub extra: BTreeMap<String, Vec<String>>,
}

/// Which part of a container's log to read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogOptions {
    /// The container; required when the pod has several.
    pub container: Option<String>,
    /// Only the last lines.
    pub tail_lines: Option<i64>,
    /// Maximum bytes requested from the kubelet.
    pub limit_bytes: Option<i64>,
    /// Only lines newer than this many seconds.
    pub since_seconds: Option<i64>,
    /// Only lines from this time on, in the node's clock; not with `since_seconds`.
    pub since_time: Option<k8s_openapi::jiff::Timestamp>,
    /// The previous instance of the container (after a restart).
    pub previous: bool,
    /// Prefix each line with its RFC 3339 timestamp.
    pub timestamps: bool,
}

/// The result of one explicit read. Never log the values.
pub struct RevealedSecret {
    /// The version read with the values.
    pub resource_version: Option<String>,
    /// The bytes by key.
    pub values: BTreeMap<String, Vec<u8>>,
}

impl std::fmt::Debug for RevealedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RevealedSecret")
            .field("resource_version", &self.resource_version)
            .finish_non_exhaustive()
    }
}

/// A Secret without its values: what the projection may know about it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SecretSummary {
    /// The Secret, with `data` and `string_data` always `None`.
    pub secret: Secret,
    /// How many keys it holds.
    pub key_count: usize,
}

/// The objects of one namespace that the projection reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NamespaceObjects {
    /// The namespace.
    pub namespace: String,
    /// Deployments.
    pub deployments: Vec<Deployment>,
    /// StatefulSets.
    pub stateful_sets: Vec<StatefulSet>,
    /// DaemonSets.
    pub daemon_sets: Vec<DaemonSet>,
    /// Jobs.
    pub jobs: Vec<Job>,
    /// CronJobs.
    pub cron_jobs: Vec<CronJob>,
    /// Pods, without `managedFields`.
    pub pods: Vec<Pod>,
    /// The metadata of the ReplicaSets, which tie a Deployment's pods to it, without
    /// `managedFields`.
    pub replica_sets: Vec<ObjectMeta>,
    /// Services.
    pub services: Vec<Service>,
    /// ConfigMaps, in full.
    pub config_maps: Vec<ConfigMap>,
    /// Secrets, without values.
    pub secrets: Vec<SecretSummary>,
    /// PersistentVolumeClaims.
    pub persistent_volume_claims: Vec<PersistentVolumeClaim>,
    /// Ingresses.
    pub ingresses: Vec<Ingress>,
    /// `HorizontalPodAutoscalers` (`autoscaling/v2`).
    pub horizontal_pod_autoscalers: Vec<HorizontalPodAutoscaler>,
    /// `PodDisruptionBudgets` (`policy/v1`).
    pub pod_disruption_budgets: Vec<PodDisruptionBudget>,
    /// Gateway API HTTPRoutes, one that does not read fully with its [`HttpRoute::errors`]; empty
    /// when the CRD is not installed.
    pub http_routes: Vec<HttpRoute>,
    /// Kinds that could not be listed, with kube-apiserver's answer.
    pub unreadable: Vec<Unreadable>,
}

/// A read that failed, as a rule because the person was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The read, as Zeabur made it.
    pub request: Denied,
    /// kube-apiserver's answer.
    pub status: Status,
}

impl Unreadable {
    /// kube-apiserver's answer, naming the resource in `details` as `NewForbidden` does when the
    /// answer did not, and the request in `denied` when it was refused.
    #[must_use]
    pub fn into_status(self) -> Status {
        let Self {
            request,
            mut status,
        } = self;
        let mut details = status.details.take().unwrap_or_default();
        if details.kind.is_empty() {
            details.kind.clone_from(&request.resource);
            details.group.clone_from(&request.group);
        }
        Status {
            details: Some(details),
            denied: status.is_refusal().then(|| Box::new(request)),
            ..status
        }
    }
}

impl From<Unreadable> for Status {
    fn from(unreadable: Unreadable) -> Self {
        unreadable.into_status()
    }
}

/// Why a read failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClusterError {
    /// kube-apiserver answered with an error status.
    #[error("kube-apiserver: {0:?}")]
    Status(Status),
    /// kube-apiserver could not be reached, or the connection failed.
    #[error("cannot reach kube-apiserver: {0}")]
    Transport(String),
    /// The answer could not be understood.
    #[error("unexpected answer from kube-apiserver: {0}")]
    Decode(String),
    /// A namespace or object name no object can have, refused before it reached
    /// kube-apiserver (a namespace that is not a DNS-1123 label, or a name a URL path cannot
    /// carry as it is); it reads as not found.
    #[error("no such object: {0}")]
    InvalidName(String),
}

impl ClusterError {
    /// The problem to show the person, about `what`.
    #[must_use]
    pub fn into_problem(self, what: &str) -> Problem {
        match self {
            Self::Status(status) => Problem::from_kubernetes(status, what),
            Self::Transport(message) => Problem::new(
                zeabur_core::problem::Kind::Unavailable,
                format!("Zeabur cannot reach the cluster's API server ({message})."),
            ),
            Self::Decode(message) => Problem::new(
                zeabur_core::problem::Kind::Internal,
                format!("Zeabur could not read the cluster's answer about {what} ({message})."),
            ),
            Self::InvalidName(message) => Problem::new(
                zeabur_core::problem::Kind::NotFound,
                format!("There is no {what}: {message}."),
            ),
        }
    }

    /// Whether a write's answer was lost: the connection failed, or the answer could not be read,
    /// so kube-apiserver may or may not have made the write.
    #[must_use]
    pub const fn is_lost(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::Decode(_))
    }

    /// Whether kube-apiserver refused the person (see [`Status::is_refusal`]).
    #[must_use]
    pub const fn is_refused(&self) -> bool {
        matches!(self, Self::Status(status) if status.is_refusal())
    }

    /// Whether kube-apiserver answered `404` (see [`Status::is_not_found`]); a name
    /// refused before it was sent is not this.
    #[must_use]
    pub const fn is_not_found(&self) -> bool {
        matches!(self, Self::Status(status) if status.is_not_found())
    }

    /// A refusal of `request` as what could not be read; any other error as it is.
    ///
    /// # Errors
    ///
    /// `self`, when it is not a refusal.
    pub fn into_unreadable(self, request: Denied) -> Result<Unreadable, Self> {
        match self {
            Self::Status(status) if status.is_refusal() => Ok(Unreadable { request, status }),
            other @ (Self::Status(_)
            | Self::Transport(_)
            | Self::Decode(_)
            | Self::InvalidName(_)) => Err(other),
        }
    }

    /// The HTTP status code, when kube-apiserver answered; `404` for a name no object can
    /// have, as kube-apiserver answers a read of a name that does not exist.
    #[must_use]
    pub const fn code(&self) -> Option<u16> {
        match self {
            Self::Status(status) => Some(status.code),
            Self::InvalidName(_) => Some(404),
            Self::Transport(_) | Self::Decode(_) => None,
        }
    }
}
