//! The [`Cluster`] port against kube-apiserver, through kube-rs, as the person a
//! [`UserClient`] is bound to.
//!
//! Secrets are listed through kube-apiserver's Table rendering with `includeObject=Metadata`,
//! the form `kubectl get secrets` prints [k8s-table]: name, type and key count, never the
//! values. Values are read only by [`Cluster::reveal_secret`].
//!
//! [k8s-table]: https://kubernetes.io/docs/reference/using-api/api-concepts/#receiving-resources-as-tables

use std::collections::BTreeMap;

use futures_util::{AsyncBufReadExt as _, TryStreamExt as _};
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use k8s_openapi::api::authentication::v1::{SelfSubjectReview, TokenRequest, TokenRequestSpec};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    ConfigMap, Namespace, PersistentVolumeClaim, Pod, Secret, Service, ServiceAccount,
};
use k8s_openapi::api::events::v1::Event;
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Status as MetaStatus};
use kube::api::{Api, AttachParams, DynamicObject, ListParams, LogParams, PostParams};
use serde::de::DeserializeOwned;
use zeabur_core::problem::{Denied, Status, StatusCause, StatusDetails};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::table::Table;

use crate::kind_schema::{self, GroupVersionKind, KindSchema};
use crate::objects::{self, AccessRules, ResourceRef, ServedResource};
use crate::port::{
    Answer, Cluster, ClusterError, ClusterEvents, ClusterPods, ClusterWorkloads, EachObject,
    ExecRequest, ExecSession, ExecStream, ExitStatus, Identity, IssuedToken, LogLines, LogOptions,
    NamespaceObjects, ObjectStates, RawList, SecretSummary, ServicePort, TerminalSize, Unreadable,
    WriteRequest, Written, write_until_exit,
};
use crate::{UserClient, names, wide};

#[expect(clippy::disallowed_types, reason = "a printer column holds any JSON")]
type Cell = serde_json::Value;

/// The buffer of each of [`Cluster::stream`]'s pipes: large enough that a file moves in
/// WebSocket frames of tens of kilobytes rather than kube's default kilobyte.
const STREAM_BUFFER: usize = 64 * 1024;

impl From<kube::Error> for ClusterError {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "kube::Error's variants depend on kube's features; every other one is transport"
    )]
    fn from(error: kube::Error) -> Self {
        match error {
            kube::Error::Api(status) => {
                let details = status
                    .details
                    .as_ref()
                    .map(|d| StatusDetails {
                        name: d.name.clone(),
                        group: d.group.clone(),
                        kind: d.kind.clone(),
                        causes: d
                            .causes
                            .iter()
                            .map(|cause| StatusCause {
                                reason: cause.reason.clone(),
                                message: cause.message.clone(),
                                field: cause.field.clone(),
                            })
                            .collect(),
                        retry_after_seconds: Some(d.retry_after_seconds).filter(|&s| s > 0),
                    })
                    .filter(|d| *d != StatusDetails::default())
                    .map(Box::new);
                Self::Status(Status {
                    details,
                    ..Status::new(status.code, status.reason.clone(), status.message.clone())
                })
            }
            kube::Error::SerdeError(e) => Self::Decode(e.to_string()),
            other => Self::Transport(other.to_string()),
        }
    }
}

/// The outcome of listing one kind: the objects, nothing (not installed), or the refusal.
type Listed<T> = crate::Listed<T, Unreadable>;

/// A built-in namespaced kind.
trait Namespaced:
    kube::Resource<DynamicType = (), Scope = k8s_openapi::NamespaceResourceScope>
    + k8s_openapi::Resource
    + Clone
    + DeserializeOwned
    + std::fmt::Debug
{
}

impl<T> Namespaced for T where
    T: kube::Resource<DynamicType = (), Scope = k8s_openapi::NamespaceResourceScope>
        + k8s_openapi::Resource
        + Clone
        + DeserializeOwned
        + std::fmt::Debug
{
}

/// Lists one kind; a `404` (the API is not installed) is an empty list, a refusal is recorded.
async fn list_kind<T>(client: &kube::Client, namespace: &str) -> Result<Listed<T>, ClusterError>
where
    T: Namespaced,
{
    match Api::<T>::namespaced(client.clone(), namespace)
        .list(&ListParams::default())
        .await
    {
        Ok(list) => Ok(Listed::new(list.items, Vec::new())),
        Err(error) => refusal(error, ResourceRef::of::<T>().listed_in(Some(namespace))),
    }
}

/// The pods, without `managedFields`: nothing reads who wrote a pod's fields, and they take more
/// memory than the rest of it.
async fn list_pods(client: &kube::Client, namespace: &str) -> Result<Listed<Pod>, ClusterError> {
    let (mut pods, refused) = list_kind::<Pod>(client, namespace).await?.partial();
    for pod in &mut pods {
        pod.metadata.managed_fields = None;
    }
    Ok(Listed::new(pods, refused))
}

/// [`list_kind`] by metadata alone, without `managedFields` (see [`list_pods`]).
async fn list_kind_metadata<T>(
    client: &kube::Client,
    namespace: &str,
) -> Result<Listed<ObjectMeta>, ClusterError>
where
    T: Namespaced,
{
    match Api::<T>::namespaced(client.clone(), namespace)
        .list_metadata(&ListParams::default())
        .await
    {
        Ok(list) => Ok(Listed::new(
            list.items
                .into_iter()
                .map(|item| ObjectMeta {
                    managed_fields: None,
                    ..item.metadata
                })
                .collect(),
            Vec::new(),
        )),
        Err(error) => refusal(error, ResourceRef::of::<T>().listed_in(Some(namespace))),
    }
}

/// Lists the `HTTPRoutes`, each read through the fields Zeabur uses.
///
/// A route with a field outside the standard channel reads. A route whose spec or status does not
/// read stays in the list with that part named in [`HttpRoute::errors`], and the rest of the list
/// goes on.
async fn list_routes(
    client: &kube::Client,
    resource: &ResourceRef,
    namespace: &str,
) -> Result<Listed<HttpRoute>, ClusterError> {
    match objects::list_raw(client, resource, Some(namespace), &ListParams::default()).await {
        Ok(list) => Ok(Listed::new(read_routes(&list)?, Vec::new())),
        Err(error) => match objects::absent_or_not_installed::<()>(client, resource, error).await {
            Ok(_) => Ok(Listed::new(Vec::new(), Vec::new())),
            Err(error) => refused(error, resource.listed_in(Some(namespace))),
        },
    }
}

fn read_routes(list: &RawList) -> Result<Vec<HttpRoute>, ClusterError> {
    list.objects()?
        .into_iter()
        .map(|object| {
            let value =
                serde_json::to_value(object).map_err(|e| ClusterError::Decode(e.to_string()))?;
            HttpRoute::from_value(value).map_err(|e| ClusterError::Decode(e.to_string()))
        })
        .collect()
}

fn refusal<T>(error: kube::Error, request: Denied) -> Result<Listed<T>, ClusterError> {
    refused(ClusterError::from(error), request)
}

fn refused<T>(error: ClusterError, request: Denied) -> Result<Listed<T>, ClusterError> {
    if error.is_not_found() {
        return Ok(Listed::new(Vec::new(), Vec::new()));
    }
    error
        .into_unreadable(request)
        .map(|refused| Listed::new(Vec::new(), vec![refused]))
}

/// Collects listed items into `into`, refusals into `unreadable`; counts what was readable.
fn take<T>(listed: Listed<T>, into: &mut Vec<T>, unreadable: &mut Vec<Unreadable>) -> usize {
    let (items, refused) = listed.partial();
    let readable = usize::from(refused.is_empty());
    *into = items;
    unreadable.extend(refused);
    readable
}

/// How an exec ended, from the `Status` the kubelet sends on the stream's error channel: `Success`,
/// or `Failure` with reason `NonZeroExitCode` and the code in a cause of reason `ExitCode`
/// [kubelet-remotecommand]. Any other failure is the runtime's, which gives a missing command no
/// code. No status at all means the stream broke.
///
/// [kubelet-remotecommand]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/kubelet/pkg/cri/streaming/remotecommand/httpstream.go
pub(crate) fn exit_status(status: Option<MetaStatus>) -> ExitStatus {
    let Some(status) = status else {
        return ExitStatus::Failed("the stream to the container ended".to_owned());
    };
    if status.status.as_deref() == Some("Success") {
        return ExitStatus::Exited(0);
    }
    if status.reason.as_deref() == Some("NonZeroExitCode") {
        let code = status
            .details
            .iter()
            .flat_map(|d| d.causes.iter().flatten())
            .find(|c| c.reason.as_deref() == Some("ExitCode"))
            .and_then(|c| c.message.as_deref()?.parse().ok());
        if let Some(code) = code {
            return ExitStatus::Exited(code);
        }
    }
    let message = status.message.unwrap_or_default();
    if message.contains("no such file or directory")
        || message.contains("executable file not found")
    {
        ExitStatus::CommandNotFound
    } else {
        ExitStatus::Failed(message)
    }
}

/// A process's standard input that closes when dropped, as [`ExecStream::input`] promises.
/// kube's writer is one half of a pipe, and dropping a half alone does not close the pipe.
pub(crate) struct Stdin(pub(crate) tokio::io::WriteHalf<tokio::io::SimplexStream>);

impl tokio::io::AsyncWrite for Stdin {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl Drop for Stdin {
    /// Shutting down the pipe's writer completes at once: it marks the pipe closed and wakes the
    /// reader, which then sends the close signal.
    fn drop(&mut self) {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let _closed =
            tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut self.0), &mut cx);
    }
}

async fn run_with_input(
    mut stdin: Stdin,
    input: &[u8],
    exit: impl Future<Output = ExitStatus>,
) -> Result<ExitStatus, ClusterError> {
    use tokio::io::AsyncWriteExt as _;
    let write = async move { stdin.write_all(input).await };
    let (status, written) = write_until_exit(exit, write).await;
    written.map_err(|e| ClusterError::Transport(e.to_string()))?;
    Ok(status)
}

/// Secrets of `namespace` without their values, through the Table rendering.
async fn secret_summaries(
    client: &kube::Client,
    namespace: &str,
) -> Result<Listed<SecretSummary>, ClusterError> {
    let request = http::Request::get(format!(
        "/api/v1/namespaces/{namespace}/secrets?includeObject=Metadata"
    ))
    .header(
        http::header::ACCEPT,
        "application/json;as=Table;v=v1;g=meta.k8s.io",
    )
    .body(Vec::new())
    .map_err(|e| ClusterError::Transport(e.to_string()))?;
    match client.request_text(request).await {
        Ok(table) => {
            parse_secret_table(table.as_bytes()).map(|items| Listed::new(items, Vec::new()))
        }
        Err(error) => refusal(
            error,
            ResourceRef::of::<Secret>().listed_in(Some(namespace)),
        ),
    }
}

/// The parts of a `meta.k8s.io/v1` Table that a Secret summary needs.
#[derive(serde::Deserialize)]
struct SecretTable {
    #[serde(rename = "columnDefinitions")]
    columns: Option<Vec<TableColumn>>,
    rows: Option<Vec<TableRow>>,
}

#[derive(serde::Deserialize)]
struct TableColumn {
    #[serde(default)]
    name: String,
}

/// A row of a `meta.k8s.io` Table.
///
/// Edge: its cells are whatever the printer columns hold.
#[derive(serde::Deserialize)]
struct TableRow {
    cells: Option<Vec<Cell>>,
    object: Option<RowObject>,
}

#[derive(serde::Deserialize)]
struct RowObject {
    #[serde(default)]
    metadata: ObjectMeta,
}

/// Reads a `meta.k8s.io/v1` Table of Secrets: the `Type` and `Data` columns and each row's
/// metadata, with the last-applied annotation hidden ([`crate::objects`]), since it may hold
/// the values. Anything else in the answer is ignored.
///
/// Edge: a Table's cells are free-form; the two read here are a string and a number.
#[expect(
    clippy::disallowed_types,
    reason = "a Table's cells are free-form; the two read here are a string and a number"
)]
fn parse_secret_table(body: &[u8]) -> Result<Vec<SecretSummary>, ClusterError> {
    let table: SecretTable =
        serde_json::from_slice(body).map_err(|e| ClusterError::Decode(e.to_string()))?;
    let columns = table
        .columns
        .ok_or_else(|| ClusterError::Decode("secret table has no columns".to_owned()))?;
    let column = |name: &str| columns.iter().position(|c| c.name == name);
    let (type_column, data_column) = (column("Type"), column("Data"));
    Ok(table
        .rows
        .unwrap_or_default()
        .into_iter()
        .map(|row| {
            let cells = row.cells.unwrap_or_default();
            let cell = |index: Option<usize>| index.and_then(|i| cells.get(i));
            let type_ = cell(type_column)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            let key_count = cell(data_column)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default();
            let mut metadata = row.object.map_or_else(ObjectMeta::default, |o| o.metadata);
            // `kubectl apply` keeps a copy of the whole Secret, values included, in an
            // annotation that the metadata carries.
            objects::hide_last_applied(&mut metadata);
            SecretSummary {
                secret: Secret {
                    metadata,
                    type_,
                    ..Secret::default()
                },
                key_count,
            }
        })
        .collect())
}

fn log_params(options: &LogOptions, follow: bool) -> LogParams {
    LogParams {
        container: options.container.clone(),
        follow,
        tail_lines: options.tail_lines,
        limit_bytes: options.limit_bytes,
        since_seconds: options.since_seconds,
        since_time: options.since_time,
        previous: options.previous,
        timestamps: options.timestamps,
        ..LogParams::default()
    }
}

async fn log_lines(
    client: &kube::Client,
    namespace: &str,
    pod: &str,
    options: &LogOptions,
    follow: bool,
) -> Result<LogLines, ClusterError> {
    names::namespace(namespace)?;
    names::name(pod)?;
    let reader = Api::<Pod>::namespaced(client.clone(), namespace)
        .log_stream(pod, &log_params(options, follow))
        .await?;
    Ok(Box::pin(futures_util::stream::try_unfold(
        reader,
        move |mut reader| async move {
            let mut bytes = Vec::new();
            let n = reader
                .read_until(b'\n', &mut bytes)
                .await
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            if n == 0 {
                return Ok(None);
            }
            let mut line = bytes.as_slice();
            if follow && let Some(content) = line.strip_suffix(b"\n") {
                line = content.strip_suffix(b"\r").unwrap_or(content);
            }
            Ok(Some((String::from_utf8_lossy(line).into_owned(), reader)))
        },
    )))
}

/// The five workload kinds and pods of `namespace`, concurrently, with how many could be read.
async fn workloads(
    client: &kube::Client,
    namespace: &str,
) -> Result<(NamespaceObjects, usize), ClusterError> {
    let (deployments, stateful_sets, daemon_sets, jobs, cron_jobs, pods, replica_sets) = futures_util::try_join!(
        list_kind::<Deployment>(client, namespace),
        list_kind::<StatefulSet>(client, namespace),
        list_kind::<DaemonSet>(client, namespace),
        list_kind::<Job>(client, namespace),
        list_kind::<CronJob>(client, namespace),
        list_pods(client, namespace),
        list_kind_metadata::<ReplicaSet>(client, namespace),
    )?;
    let mut objects = NamespaceObjects {
        namespace: namespace.to_owned(),
        ..NamespaceObjects::default()
    };
    let u = &mut objects.unreadable;
    let mut readable = 0;
    readable += take(deployments, &mut objects.deployments, u);
    readable += take(stateful_sets, &mut objects.stateful_sets, u);
    readable += take(daemon_sets, &mut objects.daemon_sets, u);
    readable += take(jobs, &mut objects.jobs, u);
    readable += take(cron_jobs, &mut objects.cron_jobs, u);
    readable += take(pods, &mut objects.pods, u);
    readable += take(replica_sets, &mut objects.replica_sets, u);
    Ok((objects, readable))
}

/// `objects`, unless nothing at all could be read: then kube-apiserver's first refusal.
pub(crate) fn all_refused(
    objects: NamespaceObjects,
    readable: usize,
) -> Result<NamespaceObjects, ClusterError> {
    if readable == 0 {
        return Err(objects.unreadable.into_iter().next().map_or_else(
            || ClusterError::Decode("no kinds".to_owned()),
            |u| ClusterError::Status(u.status),
        ));
    }
    Ok(objects)
}

/// `call`, failed as unreachable when it takes longer than `deadline`.
pub(crate) async fn within<T>(
    deadline: std::time::Duration,
    call: impl Future<Output = Result<T, ClusterError>> + Send,
) -> Result<T, ClusterError> {
    tokio::time::timeout(deadline, call)
        .await
        .unwrap_or_else(|_elapsed| {
            Err(ClusterError::Transport(format!(
                "kube-apiserver did not answer within {deadline:?}"
            )))
        })
}

fn bounded<'a, T: Send + 'a>(
    deadline: std::time::Duration,
    call: impl Future<Output = Result<T, ClusterError>> + Send + 'a,
) -> Answer<'a, T> {
    Box::pin(within(deadline, call))
}

impl Cluster for UserClient {
    fn whoami(&self) -> Answer<'_, Identity> {
        bounded(self.deadline, async move {
            let review = Api::<SelfSubjectReview>::all(self.kube().clone())
                .create(&PostParams::default(), &SelfSubjectReview::default())
                .await?;
            let user = review.status.and_then(|s| s.user_info).unwrap_or_default();
            Ok(Identity {
                username: user.username.unwrap_or_default(),
                groups: user.groups.unwrap_or_default(),
                extra: user.extra.unwrap_or_default(),
            })
        })
    }

    fn namespaces(&self) -> Answer<'_, Vec<Namespace>> {
        bounded(self.deadline, async move {
            Ok(Api::<Namespace>::all(self.kube().clone())
                .list(&ListParams::default())
                .await?
                .items)
        })
    }

    fn namespace_objects<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            let client = self.kube();
            let http_routes =
                ResourceRef::new("gateway.networking.k8s.io", "v1", "httproutes", "HTTPRoute");
            let (
                workloads,
                services,
                config_maps,
                secrets,
                claims,
                ingresses,
                autoscalers,
                budgets,
                routes,
            ) = futures_util::try_join!(
                workloads(client, namespace),
                list_kind::<Service>(client, namespace),
                list_kind::<ConfigMap>(client, namespace),
                secret_summaries(client, namespace),
                list_kind::<PersistentVolumeClaim>(client, namespace),
                list_kind::<Ingress>(client, namespace),
                list_kind::<HorizontalPodAutoscaler>(client, namespace),
                list_kind::<PodDisruptionBudget>(client, namespace),
                list_routes(client, &http_routes, namespace),
            )?;

            let (mut objects, mut readable) = workloads;
            let u = &mut objects.unreadable;
            readable += take(services, &mut objects.services, u);
            readable += take(config_maps, &mut objects.config_maps, u);
            readable += take(secrets, &mut objects.secrets, u);
            readable += take(claims, &mut objects.persistent_volume_claims, u);
            readable += take(ingresses, &mut objects.ingresses, u);
            readable += take(autoscalers, &mut objects.horizontal_pod_autoscalers, u);
            readable += take(budgets, &mut objects.pod_disruption_budgets, u);
            readable += take(routes, &mut objects.http_routes, u);
            all_refused(objects, readable)
        })
    }

    fn namespace_workloads<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            let (objects, readable) = workloads(self.kube(), namespace).await?;
            all_refused(objects, readable)
        })
    }

    fn version(&self) -> Answer<'_, String> {
        bounded(self.deadline, async move {
            Ok(self.kube().apiserver_version().await?.git_version)
        })
    }

    fn kind_schema<'a>(&'a self, kind: &'a GroupVersionKind) -> Answer<'a, Option<KindSchema>> {
        bounded(self.deadline, async move {
            kind_schema::read(self.kube(), kind).await
        })
    }

    fn readyz(&self) -> Answer<'_, String> {
        bounded(self.deadline, async move {
            let request = http::Request::get("/readyz?verbose")
                .body(Vec::new())
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            match self.kube().request_text(request).await {
                Ok(body) => Ok(body),
                // A server that is not ready answers `500` with the same plain-text list, which
                // kube reports as a status it could not parse, carrying the body as its message.
                Err(kube::Error::Api(status))
                    if status.code == 500 && status.message.contains("[-]") =>
                {
                    Ok(status.message.clone())
                }
                Err(error) => Err(error.into()),
            }
        })
    }

    fn kubeconfig_name(&self) -> Option<String> {
        self.name.clone()
    }

    fn pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, String> {
        bounded(self.deadline, async move {
            let mut lines = log_lines(self.kube(), namespace, pod, options, false).await?;
            let mut text = String::new();
            while let Some(line) = lines.try_next().await? {
                text.push_str(&line);
            }
            Ok(text)
        })
    }

    fn follow_pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, LogLines> {
        bounded(
            self.deadline,
            log_lines(self.kube(), namespace, pod, options, true),
        )
    }

    fn exec<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        request: &'a ExecRequest,
    ) -> Answer<'a, ExecSession> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            names::name(pod)?;
            let params = AttachParams::interactive_tty().container(&request.container);
            let mut process = Api::<Pod>::namespaced(self.kube().clone(), namespace)
                .exec(pod, request.command.clone(), &params)
                .await?;
            let missing =
                |what: &str| ClusterError::Decode(format!("the exec stream has no {what}"));
            let input = Stdin(process.stdin().ok_or_else(|| missing("stdin"))?);
            let output = process.stdout().ok_or_else(|| missing("stdout"))?;
            let mut sizes = process.terminal_size().ok_or_else(|| missing("TTY"))?;
            let status = process.take_status().ok_or_else(|| missing("status"))?;
            Ok(ExecSession {
                input: Box::pin(input),
                output: Box::pin(output),
                resize: Box::new(move |size: TerminalSize| {
                    // A full queue (ten pending sizes) drops this one; the next resize brings the
                    // terminal up to date.
                    let _dropped = sizes.try_send(kube::api::TerminalSize {
                        width: size.cols,
                        height: size.rows,
                    });
                }),
                // The process lives inside this future: dropping it aborts kube's stream task.
                exit: Box::pin(async move {
                    let status = status.await;
                    drop(process);
                    exit_status(status)
                }),
            })
        })
    }

    /// Closing standard input reaches the process as end of file through the `v5.channel.k8s.io`
    /// close signal [kep-4006], which kube sends when the writer is dropped.
    ///
    /// [kep-4006]: https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/4006-transition-spdy-to-websockets/README.md
    fn run<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
        input: &'a [u8],
    ) -> Answer<'a, ExitStatus> {
        Box::pin(async move {
            names::namespace(namespace)?;
            names::name(pod)?;
            let params = AttachParams::default()
                .container(container)
                .stdin(true)
                .stdout(false)
                .stderr(false);
            let pods = Api::<Pod>::namespaced(self.kube().clone(), namespace);
            let mut process = within(self.deadline, async {
                Ok(pods.exec(pod, command.to_vec(), &params).await?)
            })
            .await?;
            let status = process
                .take_status()
                .ok_or_else(|| ClusterError::Decode("the exec stream has no status".to_owned()))?;
            let stdin =
                Stdin(process.stdin().ok_or_else(|| {
                    ClusterError::Decode("the exec stream has no stdin".to_owned())
                })?);
            let result = run_with_input(stdin, input, async { exit_status(status.await) }).await;
            drop(process);
            result
        })
    }

    fn stream<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
    ) -> Answer<'a, ExecStream> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            names::name(pod)?;
            let params = AttachParams::default()
                .container(container)
                .stdin(true)
                .stdout(true)
                .stderr(true)
                .max_stdin_buf_size(STREAM_BUFFER)
                .max_stdout_buf_size(STREAM_BUFFER)
                .max_stderr_buf_size(STREAM_BUFFER);
            let mut process = Api::<Pod>::namespaced(self.kube().clone(), namespace)
                .exec(pod, command.to_vec(), &params)
                .await?;
            let missing =
                |what: &str| ClusterError::Decode(format!("the exec stream has no {what}"));
            let input = Stdin(process.stdin().ok_or_else(|| missing("stdin"))?);
            let output = process.stdout().ok_or_else(|| missing("stdout"))?;
            let error = process.stderr().ok_or_else(|| missing("stderr"))?;
            let status = process.take_status().ok_or_else(|| missing("status"))?;
            Ok(ExecStream {
                input: Box::pin(input),
                output: Box::pin(output),
                error: Box::pin(error),
                exit: Box::pin(async move {
                    let status = status.await;
                    drop(process);
                    exit_status(status)
                }),
            })
        })
    }

    fn port_forward<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        port: u16,
    ) -> Answer<'a, tokio::io::DuplexStream> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            names::name(pod)?;
            let mut forwarder = Api::<Pod>::namespaced(self.kube().clone(), namespace)
                .portforward(pod, &[port])
                .await?;
            // kube's task carries the stream until either side closes it.
            forwarder.take_stream(port).ok_or_else(|| {
                ClusterError::Decode(format!("the port-forward has no stream for port {port}"))
            })
        })
    }

    fn reveal_versioned_secret<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> Answer<'a, crate::port::RevealedSecret> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            names::name(name)?;
            let secret = Api::<Secret>::namespaced(self.kube().clone(), namespace)
                .get(name)
                .await?;
            let mut values: BTreeMap<String, Vec<u8>> = secret
                .data
                .unwrap_or_default()
                .into_iter()
                .map(|(k, v)| (k, v.0))
                .collect();
            values.extend(
                secret
                    .string_data
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(k, v)| (k, v.into_bytes())),
            );
            Ok(crate::port::RevealedSecret {
                resource_version: secret.metadata.resource_version,
                values,
            })
        })
    }

    fn cluster_pods(&self, limit: usize) -> Answer<'_, ClusterPods> {
        Box::pin(async move { wide::cluster_pods(self.kube(), limit, self.deadline).await })
    }

    fn node_pods<'a>(&'a self, node: &'a str) -> Answer<'a, Vec<Pod>> {
        Box::pin(async move {
            if !zeabur_model::kernel::dns::is_dns_subdomain(node) {
                return Err(ClusterError::InvalidName(format!(
                    "{node:?} is not a node name"
                )));
            }
            let fields =
                format!("spec.nodeName={node},status.phase!=Succeeded,status.phase!=Failed");
            let (pods, _) = wide::paged(
                self.kube(),
                "/api/v1/pods",
                Some(&fields),
                usize::MAX,
                self.deadline,
                |mut pod: Pod| {
                    // As in `list_pods`.
                    pod.metadata.managed_fields = None;
                    pod
                },
            )
            .await?;
            Ok(pods)
        })
    }

    fn cluster_workloads<'a>(
        &'a self,
        resource: &'a ResourceRef,
        limit: usize,
    ) -> Answer<'a, Option<ClusterWorkloads>> {
        Box::pin(async move {
            wide::cluster_workloads(self.kube(), resource, limit, self.deadline).await
        })
    }

    fn list_each<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        limit: usize,
        each: &'a mut EachObject<'a>,
    ) -> Answer<'a, Option<bool>> {
        Box::pin(async move {
            names::optional_namespace(namespace)?;
            wide::list_each(self.kube(), resource, namespace, limit, self.deadline, each).await
        })
    }

    fn cluster_events(&self, limit: usize) -> Answer<'_, ClusterEvents> {
        Box::pin(async move { wide::cluster_events(self.kube(), limit, self.deadline).await })
    }

    fn serves<'a>(&'a self, group_version: &'a str) -> Answer<'a, Option<bool>> {
        bounded(self.deadline, async move {
            wide::serves(self.kube(), group_version).await
        })
    }

    fn served_resources(&self) -> Answer<'_, Vec<ServedResource>> {
        bounded(self.deadline, async move {
            objects::served_resources(self.kube()).await
        })
    }

    /// Edge: any kind the cluster serves.
    #[expect(clippy::disallowed_types, reason = "any kind the cluster serves")]
    fn list_objects<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Vec<DynamicObject>>> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            objects::list_objects(self.kube(), resource, namespace).await
        })
    }

    fn list_table<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Table>> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            objects::list_table(self.kube(), resource, namespace).await
        })
    }

    fn list_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Vec<ObjectMeta>>> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            objects::list_metadata(self.kube(), resource, namespace).await
        })
    }

    fn named_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
    ) -> Answer<'a, Vec<ObjectMeta>> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            names::name(name)?;
            objects::selected_metadata(
                self.kube(),
                resource,
                namespace,
                &ListParams::default().fields(&format!("metadata.name={name}")),
            )
            .await
        })
    }

    fn list_served_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: &'a str,
    ) -> Answer<'a, Option<Vec<ObjectMeta>>> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            objects::list_served_metadata(self.kube(), resource, namespace).await
        })
    }

    fn access_rules<'a>(&'a self, namespace: &'a str) -> Answer<'a, AccessRules> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            objects::access_rules(self.kube(), namespace).await
        })
    }

    fn review_access<'a>(&'a self, request: &'a Denied) -> Answer<'a, bool> {
        bounded(self.deadline, async move {
            objects::review_access(self.kube(), request).await
        })
    }

    fn review_access_of<'a>(&'a self, who: &'a Identity, request: &'a Denied) -> Answer<'a, bool> {
        bounded(self.deadline, async move {
            objects::review_access_of(self.kube(), who, request).await
        })
    }

    fn list_raw<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, RawList> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            objects::list_raw(self.kube(), resource, namespace, &ListParams::default()).await
        })
    }

    fn list_raw_labelled<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        key: &'a str,
        value: &'a str,
    ) -> Answer<'a, RawList> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            let params = ListParams::default().labels(&format!("{key}={value}"));
            objects::list_raw(self.kube(), resource, namespace, &params).await
        })
    }

    fn list_labelled<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        key: &'a str,
        value: &'a str,
    ) -> Answer<'a, Vec<ObjectMeta>> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            objects::list_labelled(self.kube(), resource, namespace, &format!("{key}={value}"))
                .await
        })
    }

    fn list_events<'a>(&'a self, namespace: &'a str, fields: &'a str) -> Answer<'a, Vec<Event>> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            let events = Api::<Event>::namespaced(self.kube().clone(), namespace)
                .list(&ListParams::default().fields(fields))
                .await?;
            Ok(events.items)
        })
    }

    /// Edge: any kind the cluster serves.
    #[expect(clippy::disallowed_types, reason = "any kind the cluster serves")]
    fn get_object<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
    ) -> Answer<'a, Option<DynamicObject>> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            names::name(name)?;
            objects::get_object(self.kube(), resource, namespace, name).await
        })
    }

    fn watch_object<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
        timeout: std::time::Duration,
    ) -> ObjectStates<'a> {
        if let Err(error) = names::optional_namespace(namespace).and_then(|()| names::name(name)) {
            return Box::pin(futures_util::stream::once(async { Err(error) }));
        }
        crate::watch::object(self.kube(), resource, namespace, name, timeout)
    }

    // ── Writes ───────────────────────────────────────────────────────────────────────────────

    fn write<'a>(&'a self, request: &'a WriteRequest) -> Answer<'a, Written> {
        bounded(self.deadline, async move {
            crate::write::write(self.kube(), request).await
        })
    }

    fn request_token<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
        seconds: i64,
    ) -> Answer<'a, IssuedToken> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
            names::name(name)?;
            let request = TokenRequest {
                spec: TokenRequestSpec {
                    expiration_seconds: Some(seconds),
                    ..TokenRequestSpec::default()
                },
                ..TokenRequest::default()
            };
            let answer = Api::<ServiceAccount>::namespaced(self.kube().clone(), namespace)
                .create_token_request(name, &PostParams::default(), &request)
                .await?;
            let status = answer.status.ok_or_else(|| {
                ClusterError::Decode("the TokenRequest came back without a status".to_owned())
            })?;
            Ok(IssuedToken {
                token: status.token,
                expires_at: status.expiration_timestamp.0,
            })
        })
    }

    // ── Reads for releases, storage and YAML edits ───────────────────────────────────────────

    fn proxy_get<'a>(
        &'a self,
        service: &'a ServicePort,
        path_and_query: &'a str,
    ) -> Answer<'a, String> {
        bounded(self.deadline, async move {
            use futures_util::AsyncReadExt as _;
            const LIMIT: u64 = 16 << 20;
            names::namespace(&service.namespace)?;
            names::name(&service.name)?;
            let request = http::Request::get(proxy_path(service, path_and_query)?)
                .header(http::header::ACCEPT, "application/json")
                .body(Vec::new())
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            let stream = self.kube().request_stream(request).await?;
            let mut bytes = Vec::new();
            std::pin::pin!(stream)
                .take(LIMIT + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            if bytes.len() > 16 << 20 {
                return Err(ClusterError::Decode(
                    "The answer exceeds 16 MiB.".to_owned(),
                ));
            }
            String::from_utf8(bytes).map_err(|e| ClusterError::Decode(e.to_string()))
        })
    }
}

/// The service proxy's path for `path_and_query` of `service`. Refuses a path that does not
/// start with `/` or that climbs out of the proxy (`..`), so a mistake in Zeabur's own paths
/// cannot reach another of kube-apiserver's.
fn proxy_path(service: &ServicePort, path_and_query: &str) -> Result<String, ClusterError> {
    let path = path_and_query.split('?').next().unwrap_or_default();
    if !path.starts_with('/') || path.split('/').any(|segment| segment == "..") {
        return Err(ClusterError::Transport(format!(
            "{path_and_query:?} is not a path for the service proxy"
        )));
    }
    Ok(format!(
        "/api/v1/namespaces/{}/services/{}:{}/proxy{path_and_query}",
        service.namespace, service.name, service.port
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_clear_access_decision_is_a_yes_or_no() {
        use serde_json::json;
        let right = Denied::new("get", "proxy.zeabur.com", "logs", Some("shop"), None);
        for (answer, expected) in [
            (json!({"status":{"allowed":true}}), Some(true)),
            (json!({"status":{"allowed":false}}), Some(false)),
            (json!({}), None),
            (json!({"status":{}}), None),
            (json!({"status":{"allowed":true,"denied":true}}), None),
            (
                json!({"status":{"allowed":false,"evaluationError":"timeout"}}),
                None,
            ),
            (
                json!({"status":{"allowed":true,"evaluationError":"timeout"}}),
                None,
            ),
        ] {
            let server = tower::service_fn(move |_: http::Request<kube::client::Body>| {
                let body = kube::client::Body::from(serde_json::to_vec(&answer).unwrap());
                std::future::ready(Ok::<_, std::io::Error>(http::Response::new(body)))
            });
            let client = kube::Client::new(server, "default");
            assert_eq!(objects::review_access(&client, &right).await.ok(), expected);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn info_and_stream_opening_observe_the_cluster_deadline() {
        let server = tower::service_fn(|_: http::Request<kube::client::Body>| {
            std::future::pending::<Result<http::Response<kube::client::Body>, std::io::Error>>()
        });
        let client = UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: crate::DEADLINE,
        };
        let check = async {
            assert!(matches!(
                client.zeabur_info().await,
                Err(crate::ConnectError::Read(_))
            ));
            let request = ExecRequest {
                container: "web".to_owned(),
                command: vec!["sh".to_owned()],
            };
            let command = &request.command;
            let errors = [
                client
                    .follow_pod_logs("shop", "web", &LogOptions::default())
                    .await
                    .err(),
                client.exec("shop", "web", &request).await.err(),
                client.run("shop", "web", "web", command, &[]).await.err(),
                client.stream("shop", "web", "web", command).await.err(),
                client.port_forward("shop", "web", 80).await.err(),
            ];
            for error in errors {
                assert!(
                    matches!(error, Some(ClusterError::Transport(_))),
                    "{error:?}"
                );
            }
        };
        tokio::time::timeout(7 * client.deadline, check)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn route_refusals_depend_on_gateway_discovery() {
        let resource =
            ResourceRef::new("gateway.networking.k8s.io", "v1", "httproutes", "HTTPRoute");
        for installed in [false, true] {
            let server = tower::service_fn(
                move |request: http::Request<kube::client::Body>| async move {
                    let (code, body) = match request.uri().path() {
                        "/apis/gateway.networking.k8s.io/v1" if installed => (
                            200,
                            serde_json::json!({
                                "groupVersion": "gateway.networking.k8s.io/v1",
                                "resources": [{"name":"httproutes","singularName":"httproute","namespaced":true,"kind":"HTTPRoute","verbs":["list"]}]
                            }),
                        ),
                        "/apis/gateway.networking.k8s.io/v1" => (
                            404,
                            serde_json::json!({"code":404,"status":"Failure","reason":"NotFound"}),
                        ),
                        "/apis/gateway.networking.k8s.io/v1/namespaces/shop/httproutes" => (
                            403,
                            serde_json::json!({"code":403,"status":"Failure","reason":"Forbidden"}),
                        ),
                        path => panic!("{path}"),
                    };
                    Ok::<_, std::io::Error>(
                        http::Response::builder()
                            .status(code)
                            .body(kube::client::Body::from(body.to_string().into_bytes()))
                            .unwrap(),
                    )
                },
            );
            let client = kube::Client::new(server, "default");
            let (_, refused) = list_routes(&client, &resource, "shop")
                .await
                .unwrap()
                .partial();
            assert_eq!(
                refused.first().map(|r| r.status.code),
                installed.then_some(403)
            );
        }
    }

    fn log_client(broken: bool) -> UserClient {
        use hyper::body::{Bytes, Frame};
        let server = tower::service_fn(move |_: http::Request<kube::client::Body>| async move {
            let last = if broken {
                Err(std::io::Error::other("connection reset"))
            } else {
                Ok(Frame::data(Bytes::from_static(b"\xaa\xff!\n\nfinished")))
            };
            let chunks = futures_util::stream::iter([
                Ok(Frame::data(Bytes::from_static(b"started\r\n\xe9\x9b"))),
                last,
            ]);
            Ok::<_, std::convert::Infallible>(http::Response::new(http_body_util::StreamBody::new(
                chunks,
            )))
        });
        UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: crate::DEADLINE,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn snapshot_and_follow_keep_lines_with_invalid_utf8() {
        let client = log_client(false);
        let options = LogOptions::default();
        let text = client.pod_logs("shop", "web", &options).await.unwrap();
        assert_eq!(text, "started\r\n雪�!\n\nfinished");
        let lines = client
            .follow_pod_logs("shop", "web", &options)
            .await
            .unwrap();
        tokio::time::advance(2 * client.deadline).await;
        assert_eq!(
            lines.try_collect::<Vec<_>>().await.unwrap(),
            ["started", "雪�!", "", "finished"]
        );
    }

    #[tokio::test]
    async fn a_broken_log_connection_is_a_transport_error() {
        let client = log_client(true);
        let options = LogOptions::default();
        let text = client.pod_logs("shop", "web", &options).await;
        assert!(matches!(text, Err(ClusterError::Transport(_))));
        let mut lines = client
            .follow_pod_logs("shop", "web", &options)
            .await
            .unwrap();
        assert_eq!(lines.try_next().await.unwrap().as_deref(), Some("started"));
        assert!(matches!(
            lines.try_next().await,
            Err(ClusterError::Transport(_))
        ));
    }

    #[tokio::test]
    async fn forwarding_selects_slices_by_service_name() {
        use serde_json::json;

        use crate::forward::ready_pod;

        let server = tower::service_fn(|request: http::Request<kube::client::Body>| async move {
            let uri = request.uri();
            let answer = match uri.path() {
                "/api/v1/namespaces/shop/services/web" => json!({
                    "apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"},
                    "spec": {"ports": [{"name": "http", "port": 80, "targetPort": "http"}]}
                }),
                "/apis/discovery.k8s.io/v1/namespaces/shop/endpointslices" => {
                    let selected = form_urlencoded::parse(
                        uri.query().unwrap_or_default().as_bytes(),
                    )
                    .any(|(key, value)| {
                        key == "labelSelector" && value == "kubernetes.io/service-name=web"
                    });
                    assert!(selected, "{uri}");
                    json!({"items": [{
                        "metadata": {"labels": {"kubernetes.io/service-name": "web"}},
                        "addressType": "IPv4", "ports": [{"name": "http", "port": 8080}],
                        "endpoints": [{"addresses": ["10.0.0.1"], "targetRef": {"kind":"Pod", "name":"web-1"}}]
                    }]})
                }
                _ => panic!("{uri}"),
            };
            Ok::<_, std::convert::Infallible>(http::Response::new(kube::client::Body::from(
                answer.to_string().into_bytes(),
            )))
        });
        let client = UserClient {
            client: kube::Client::new(server, "default"),
            name: None,
            deadline: crate::DEADLINE,
        };
        let target = ready_pod(&client, "shop", "web", 80).await.unwrap();
        assert_eq!((target.pod.as_str(), target.port), ("web-1", 8080));
    }

    #[tokio::test]
    async fn setup_returns_the_exit_status_with_input_pending() {
        let (_reader, writer) = tokio::io::simplex(1024);
        let input = vec![0; 4096];
        let setup = run_with_input(Stdin(writer), &input, async { ExitStatus::Exited(1) });
        let status = tokio::time::timeout(std::time::Duration::from_secs(1), setup)
            .await
            .unwrap();
        assert_eq!(status.unwrap(), ExitStatus::Exited(1));
    }

    #[tokio::test]
    async fn dropped_stdin_reaches_the_reader_as_end_of_file() {
        use tokio::io::AsyncReadExt as _;
        let (mut reader, writer) = tokio::io::simplex(4);
        let mut read = Vec::new();
        let setup = run_with_input(Stdin(writer), b"kubeconfig", async {
            reader.read_to_end(&mut read).await.unwrap();
            ExitStatus::Exited(0)
        });
        let status = tokio::time::timeout(std::time::Duration::from_secs(1), setup)
            .await
            .expect("end of file")
            .unwrap();
        assert_eq!(status, ExitStatus::Exited(0));
        assert_eq!(read, b"kubeconfig");
    }

    /// Given a route with a filter type outside the standard channel and one with a field of the
    /// wrong type, when the list is read, then both stay in the list and the second names its
    /// spec.
    #[test]
    fn a_route_that_does_not_read_stays_in_the_list_with_its_gap() {
        let resource =
            ResourceRef::new("gateway.networking.k8s.io", "v1", "httproutes", "HTTPRoute");
        let body = serde_json::json!({"items": [
            {"apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
             "metadata": {"name": "fine"}, "spec": {"hostnames": ["a.example.test"]}},
            {"apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
             "metadata": {"name": "odd"},
             "spec": {"rules": [{"filters": [{"type": "UnknownFilter"}]}]}},
            {"apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
             "metadata": {"name": "broken"}, "spec": {"hostnames": "a.example.test"}},
        ]});
        let list = RawList::new(&resource, serde_json::to_vec(&body).unwrap());
        let routes = read_routes(&list).unwrap();
        let names: Vec<_> = routes.iter().map(|r| r.metadata.name.as_deref()).collect();
        assert_eq!(names, [Some("fine"), Some("odd"), Some("broken")]);
        let failed: Vec<_> = routes.iter().map(|r| r.errors.len()).collect();
        assert_eq!(failed, [0, 0, 1]);
        assert_eq!(routes[2].errors[0].causes()[0].field, "spec");
    }

    fn ended(json: serde_json::Value) -> ExitStatus {
        exit_status(Some(serde_json::from_value(json).unwrap()))
    }

    #[test]
    fn an_exec_ends_with_the_kubelets_exit_code() {
        assert_eq!(
            ended(serde_json::json!({"status": "Success"})),
            ExitStatus::Exited(0)
        );
        let failed = ended(serde_json::json!({
            "status": "Failure", "reason": "NonZeroExitCode",
            "message": "command terminated with non-zero exit code: error executing command [sh -c exit 3], exit code 3",
            "details": {"causes": [{"reason": "ExitCode", "message": "3"}]}
        }));
        assert_eq!(failed, ExitStatus::Exited(3));
    }

    #[test]
    fn a_missing_shell_is_told_apart_from_other_failures() {
        let missing = ended(serde_json::json!({
            "status": "Failure", "reason": "InternalError",
            "message": "Internal error occurred: error executing command in container: failed to exec in container: failed to start exec \"x\": OCI runtime exec failed: exec failed: unable to start container process: exec: \"/bin/sh\": stat /bin/sh: no such file or directory: unknown"
        }));
        assert_eq!(missing, ExitStatus::CommandNotFound);
        let other = ended(serde_json::json!({
            "status": "Failure", "reason": "InternalError", "message": "container is paused"
        }));
        assert_eq!(other, ExitStatus::Failed("container is paused".to_owned()));
        assert!(matches!(exit_status(None), ExitStatus::Failed(_)));
    }

    #[test]
    fn the_proxy_path_names_the_service_port_and_stays_under_it() {
        let service = ServicePort {
            namespace: "observability".to_owned(),
            name: "vm".to_owned(),
            port: "8428".to_owned(),
        };
        assert_eq!(
            proxy_path(&service, "/api/v1/query_range?query=up&step=15").unwrap(),
            "/api/v1/namespaces/observability/services/vm:8428/proxy/api/v1/query_range?query=up&step=15"
        );
        for path in ["api/v1/query", "/../../secrets", "/api/../x?y=1"] {
            assert!(proxy_path(&service, path).is_err(), "{path}");
        }
    }

    #[test]
    fn kube_apiservers_retry_hint_is_kept() {
        let status: kube::core::Status = serde_json::from_value(serde_json::json!({
            "kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 429,
            "reason": "TooManyRequests", "message": "storage is (re)initializing",
            "details": {"retryAfterSeconds": 1}
        }))
        .unwrap();
        let ClusterError::Status(kept) = ClusterError::from(kube::Error::Api(status.boxed()))
        else {
            panic!("not a status");
        };
        assert_eq!(kept.retry_after_seconds(), Some(1));
        assert_eq!((kept.code, kept.reason.as_str()), (429, "TooManyRequests"));
    }

    /// Given kube-apiserver's two kinds of `422` to a JSON Patch (bodies as k3s v1.36.5 sends
    /// them), the one for a patch that does not apply names no field, the one for an invalid
    /// result does.
    #[test]
    fn a_patch_that_does_not_apply_is_told_from_an_invalid_one() {
        let kept = |body: serde_json::Value| {
            let status: kube::core::Status = serde_json::from_value(body).unwrap();
            let ClusterError::Status(kept) = ClusterError::from(kube::Error::Api(status.boxed()))
            else {
                panic!("not a status");
            };
            kept
        };
        let not_applied = kept(serde_json::json!({
            "kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 422,
            "reason": "Invalid", "details": {},
            "message": "the server rejected our request due to an error in our request"
        }));
        assert!(!not_applied.names_invalid_field());
        assert_eq!(not_applied.details, None);
        let invalid = kept(serde_json::json!({
            "kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 422,
            "reason": "Invalid",
            "message": "Deployment.apps \"d\" is invalid: spec.replicas: Invalid value: -1",
            "details": {"name": "d", "group": "apps", "kind": "Deployment", "causes": [
                {"reason": "FieldValueInvalid", "message": "Invalid value: -1",
                 "field": "spec.replicas"}]}
        }));
        assert!(invalid.names_invalid_field());
        // The object and the field travel on, for the problem's summary and `fields`.
        assert_eq!(
            invalid.details.as_deref(),
            Some(&StatusDetails {
                name: "d".to_owned(),
                group: "apps".to_owned(),
                kind: "Deployment".to_owned(),
                causes: vec![StatusCause {
                    field: "spec.replicas".to_owned(),
                    reason: "FieldValueInvalid".to_owned(),
                    message: "Invalid value: -1".to_owned(),
                }],
                retry_after_seconds: None,
            })
        );
    }

    #[test]
    fn a_secret_table_gives_type_and_key_count_but_no_values() {
        let table = serde_json::json!({
            "kind": "Table",
            "apiVersion": "meta.k8s.io/v1",
            "columnDefinitions": [
                {"name": "Name"}, {"name": "Type"}, {"name": "Data"}, {"name": "Age"}
            ],
            "rows": [{
                "cells": ["db", "Opaque", 2, "5d"],
                "object": {"kind": "PartialObjectMetadata", "apiVersion": "meta.k8s.io/v1",
                           "metadata": {"name": "db", "namespace": "shop",
                                        "labels": {"app": "db"}}}
            }]
        });
        let secrets = parse_secret_table(&serde_json::to_vec(&table).unwrap()).unwrap();
        assert_eq!(secrets.len(), 1);
        let summary = &secrets[0];
        assert_eq!(summary.secret.metadata.name.as_deref(), Some("db"));
        assert_eq!(summary.secret.type_.as_deref(), Some("Opaque"));
        assert_eq!(summary.key_count, 2);
        assert!(summary.secret.data.is_none() && summary.secret.string_data.is_none());
    }

    #[test]
    fn a_secret_table_with_null_rows_or_cells_is_empty_or_unreadable_per_row() {
        let null_rows = serde_json::json!({"columnDefinitions":[{"name":"Type"}],"rows":null});
        assert_eq!(
            parse_secret_table(&serde_json::to_vec(&null_rows).unwrap())
                .unwrap()
                .len(),
            0
        );
        let null_cells = serde_json::json!({"columnDefinitions":[{"name":"Type"}],"rows":[{"cells":null,
            "object":{"metadata":{"name":"db"}}}]});
        let secrets = parse_secret_table(&serde_json::to_vec(&null_cells).unwrap()).unwrap();
        assert_eq!(secrets[0].secret.metadata.name.as_deref(), Some("db"));
        assert_eq!(secrets[0].key_count, 0);
    }

    #[test]
    fn a_secret_table_hides_the_values_kubectl_apply_copied_into_an_annotation() {
        let applied =
            serde_json::json!({"apiVersion":"v1","data":{"password":"aHVudGVyMg=="},"kind":"Secret"})
                .to_string();
        let table = serde_json::json!({
            "kind": "Table",
            "apiVersion": "meta.k8s.io/v1",
            "columnDefinitions": [{"name": "Name"}, {"name": "Type"}, {"name": "Data"}],
            "rows": [{
                "cells": ["db", "Opaque", 1],
                "object": {"kind": "PartialObjectMetadata", "apiVersion": "meta.k8s.io/v1",
                           "metadata": {"name": "db", "namespace": "shop", "annotations": {
                               "kubectl.kubernetes.io/last-applied-configuration": applied
                           }}}
            }]
        });
        let secrets = parse_secret_table(&serde_json::to_vec(&table).unwrap()).unwrap();
        let text = serde_json::to_string(&secrets[0].secret).unwrap();
        assert!(!text.contains("aHVudGVyMg=="), "{text}");
        assert_eq!(
            secrets[0].secret.metadata.annotations.as_ref().unwrap()["kubectl.kubernetes.io/last-applied-configuration"],
            objects::HIDDEN
        );
    }
}
