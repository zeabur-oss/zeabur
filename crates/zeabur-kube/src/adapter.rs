//! The [`Cluster`] port against kube-apiserver, through kube-rs, as the person a
//! [`UserClient`] is bound to.
//!
//! Secrets are listed through kube-apiserver's Table rendering with `includeObject=Metadata`,
//! the form `kubectl get secrets` prints [k8s-table]: name, type and key count, never the
//! values. Values are read only by [`Cluster::reveal_secret`].
//!
//! [k8s-table]: https://kubernetes.io/docs/reference/using-api/api-concepts/#receiving-resources-as-tables

use std::collections::{BTreeMap, BTreeSet};

use futures_util::{AsyncBufReadExt as _, TryStreamExt as _};
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::authentication::v1::{SelfSubjectReview, TokenRequest, TokenRequestSpec};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    ConfigMap, Namespace, Node, PersistentVolumeClaim, Pod, Secret, Service, ServiceAccount,
};
use k8s_openapi::api::networking::v1::{Ingress, IngressClass};
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Status as MetaStatus};
use k8s_openapi::kube_aggregator::pkg::apis::apiregistration::v1::APIService;
use kube::api::{Api, AttachParams, DynamicObject, ListParams, LogParams, PostParams};
use serde::de::DeserializeOwned;
use zeabur_core::problem::{Denied, Status, StatusCause, StatusDetails};
use zeabur_model::adapters::label;
use zeabur_model::adapters::provenance::{
    ChartLabel, HELM_CHART_LABEL, HELM_RELEASE_NAME_ANNOTATION, HELM_RELEASE_NAMESPACE_ANNOTATION,
    Tool, detect_tool, parse_chart_label,
};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::table::Table;

use crate::gateway_class::GatewayClass;
use crate::helm_controller::helmcharts::HelmChart;
use crate::objects::{self, AccessRules, ResourceRef, ServedResource};
use crate::port::{
    Answer, Cluster, ClusterError, ClusterEvents, ClusterFacts, ClusterPods, ExecRequest,
    ExecSession, ExecStream, ExitStatus, HelmRelease, Identity, IssuedToken, LogLines, LogOptions,
    NamespaceObjects, ObjectStates, RawList, SecretSummary, ServicePort, TerminalSize, Unreadable,
    WriteRequest, Written,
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
enum Listed<T> {
    Items(Vec<T>),
    Refused(Unreadable),
}

/// Lists one kind; a `404` (the API is not installed) is an empty list, a refusal is recorded.
async fn list_kind<T>(api: Api<T>, resource: &str) -> Result<Listed<T>, ClusterError>
where
    T: kube::Resource + Clone + DeserializeOwned + std::fmt::Debug,
{
    match api.list(&ListParams::default()).await {
        Ok(list) => Ok(Listed::Items(list.items)),
        Err(error) => refusal(error, resource),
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
    name: &str,
) -> Result<Listed<HttpRoute>, ClusterError> {
    match objects::list_raw(client, resource, Some(namespace)).await {
        Ok(list) => Ok(Listed::Items(read_routes(&list)?)),
        Err(error) => refused(error, name),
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

/// Lists only the metadata of one kind, for counting and labels.
async fn list_metadata<T>(api: Api<T>, resource: &str) -> Result<Listed<ObjectMeta>, ClusterError>
where
    T: kube::Resource + Clone + DeserializeOwned + std::fmt::Debug,
{
    match api.list_metadata(&ListParams::default()).await {
        Ok(list) => Ok(Listed::Items(
            list.items.into_iter().map(|o| o.metadata).collect(),
        )),
        Err(error) => refusal(error, resource),
    }
}

fn refusal<T>(error: kube::Error, resource: &str) -> Result<Listed<T>, ClusterError> {
    refused(ClusterError::from(error), resource)
}

fn refused<T>(error: ClusterError, resource: &str) -> Result<Listed<T>, ClusterError> {
    if error.is_not_found() {
        return Ok(Listed::Items(Vec::new()));
    }
    error.into_unreadable(resource).map(Listed::Refused)
}

/// Collects listed items into `into`, refusals into `unreadable`; counts what was readable.
fn take<T>(listed: Listed<T>, into: &mut Vec<T>, unreadable: &mut Vec<Unreadable>) -> usize {
    match listed {
        Listed::Items(items) => {
            *into = items;
            1
        }
        Listed::Refused(refused) => {
            unreadable.push(refused);
            0
        }
    }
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
struct Stdin(tokio::io::WriteHalf<tokio::io::SimplexStream>);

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
        Ok(table) => parse_secret_table(table.as_bytes()).map(Listed::Items),
        Err(error) => refusal(error, "secrets"),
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
        since_seconds: options.since_seconds,
        previous: options.previous,
        timestamps: options.timestamps,
        ..LogParams::default()
    }
}

/// The five workload kinds and pods of `namespace`, concurrently, with how many could be read.
async fn workloads(
    client: &kube::Client,
    namespace: &str,
) -> Result<(NamespaceObjects, usize), ClusterError> {
    let ns = |c: &kube::Client| c.clone();
    let (deployments, stateful_sets, daemon_sets, jobs, cron_jobs, pods) = futures_util::try_join!(
        list_kind(
            Api::<Deployment>::namespaced(ns(client), namespace),
            "deployments.apps"
        ),
        list_kind(
            Api::<StatefulSet>::namespaced(ns(client), namespace),
            "statefulsets.apps"
        ),
        list_kind(
            Api::<DaemonSet>::namespaced(ns(client), namespace),
            "daemonsets.apps"
        ),
        list_kind(Api::<Job>::namespaced(ns(client), namespace), "jobs.batch"),
        list_kind(
            Api::<CronJob>::namespaced(ns(client), namespace),
            "cronjobs.batch"
        ),
        list_kind(Api::<Pod>::namespaced(ns(client), namespace), "pods"),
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
    Ok((objects, readable))
}

/// `objects`, unless nothing at all could be read: then kube-apiserver's first refusal.
fn all_refused(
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
            let ns = |c: &kube::Client| c.clone();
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
                list_kind(
                    Api::<Service>::namespaced(ns(client), namespace),
                    "services"
                ),
                list_kind(
                    Api::<ConfigMap>::namespaced(ns(client), namespace),
                    "configmaps"
                ),
                secret_summaries(client, namespace),
                list_kind(
                    Api::<PersistentVolumeClaim>::namespaced(ns(client), namespace),
                    "persistentvolumeclaims"
                ),
                list_kind(
                    Api::<Ingress>::namespaced(ns(client), namespace),
                    "ingresses.networking.k8s.io"
                ),
                list_kind(
                    Api::<HorizontalPodAutoscaler>::namespaced(ns(client), namespace),
                    "horizontalpodautoscalers.autoscaling"
                ),
                list_kind(
                    Api::<PodDisruptionBudget>::namespaced(ns(client), namespace),
                    "poddisruptionbudgets.policy"
                ),
                list_routes(
                    client,
                    &http_routes,
                    namespace,
                    "httproutes.gateway.networking.k8s.io"
                ),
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
            names::namespace(namespace)?;
            names::name(pod)?;
            Ok(Api::<Pod>::namespaced(self.kube().clone(), namespace)
                .logs(pod, &log_params(options, false))
                .await?)
        })
    }

    fn follow_pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, LogLines> {
        Box::pin(async move {
            names::namespace(namespace)?;
            names::name(pod)?;
            let reader = Api::<Pod>::namespaced(self.kube().clone(), namespace)
                .log_stream(pod, &log_params(options, true))
                .await?;
            let lines: LogLines = Box::pin(
                reader
                    .lines()
                    .map_err(|e| ClusterError::Transport(e.to_string())),
            );
            Ok(lines)
        })
    }

    fn exec<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        request: &'a ExecRequest,
    ) -> Answer<'a, ExecSession> {
        Box::pin(async move {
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
            use tokio::io::AsyncWriteExt as _;
            names::namespace(namespace)?;
            names::name(pod)?;
            let params = AttachParams::default()
                .container(container)
                .stdin(true)
                .stdout(false)
                .stderr(false);
            let mut process = Api::<Pod>::namespaced(self.kube().clone(), namespace)
                .exec(pod, command.to_vec(), &params)
                .await?;
            let status = process
                .take_status()
                .ok_or_else(|| ClusterError::Decode("the exec stream has no status".to_owned()))?;
            let mut stdin =
                Stdin(process.stdin().ok_or_else(|| {
                    ClusterError::Decode("the exec stream has no stdin".to_owned())
                })?);
            stdin
                .write_all(input)
                .await
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            drop(stdin);
            let status = status.await;
            drop(process);
            Ok(exit_status(status))
        })
    }

    fn stream<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
    ) -> Answer<'a, ExecStream> {
        Box::pin(async move {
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
        Box::pin(async move {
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

    fn reveal_secret<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> Answer<'a, BTreeMap<String, Vec<u8>>> {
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
            Ok(values)
        })
    }

    fn cluster_facts(&self) -> Answer<'_, ClusterFacts> {
        bounded(self.deadline, async move {
            let client = self.kube();
            let c = || client.clone();
            let (version, nodes, crds, api_services, ingress_classes, gateways, k3s_charts) = futures_util::join!(
                client.apiserver_version(),
                list_metadata(Api::<Node>::all(c()), "nodes"),
                list_metadata(
                    Api::<CustomResourceDefinition>::all(c()),
                    "customresourcedefinitions.apiextensions.k8s.io"
                ),
                list_metadata(
                    Api::<APIService>::all(c()),
                    "apiservices.apiregistration.k8s.io"
                ),
                list_kind(
                    Api::<IngressClass>::all(c()),
                    "ingressclasses.networking.k8s.io"
                ),
                list_kind(
                    Api::<GatewayClass>::all(c()),
                    "gatewayclasses.gateway.networking.k8s.io"
                ),
                list_kind(Api::<HelmChart>::all(c()), "helmcharts.helm.cattle.io"),
            );

            let mut facts = ClusterFacts {
                version: version.map(|v| v.git_version).map_err(ClusterError::from)?,
                ..ClusterFacts::default()
            };
            let mut metas = Vec::new();
            if take(nodes?, &mut metas, &mut facts.unreadable) == 1 {
                facts.nodes = Some(metas.len());
            }
            let names = |metas: Vec<ObjectMeta>| -> BTreeSet<String> {
                metas.into_iter().filter_map(|m| m.name).collect()
            };
            let mut metas = Vec::new();
            take(crds?, &mut metas, &mut facts.unreadable);
            facts.crds = names(metas);
            let mut metas = Vec::new();
            take(api_services?, &mut metas, &mut facts.unreadable);
            facts.api_services = names(metas);
            let mut classes = Vec::new();
            take(ingress_classes?, &mut classes, &mut facts.unreadable);
            facts.ingress_controllers = classes
                .into_iter()
                .filter_map(|c| c.spec.and_then(|s| s.controller))
                .collect();
            let mut classes = Vec::new();
            take(gateways?, &mut classes, &mut facts.unreadable);
            facts.gateway_controllers = classes
                .into_iter()
                .map(|c| c.spec.controller_name)
                .collect();
            let mut charts = Vec::new();
            take(k3s_charts?, &mut charts, &mut facts.unreadable);
            facts.k3s_helm_chart_versions = chart_versions(&charts);
            facts.k3s_helm_chart_labels = chart_labels(&charts);
            facts.rke2_packaged_charts = rke2_packaged(&charts);
            facts.helm_controller_releases = helm_controller_releases(&charts);
            facts.k3s_helm_charts = charts
                .into_iter()
                .filter_map(|c| {
                    let key = format!(
                        "{}/{}",
                        c.metadata.namespace.as_deref().unwrap_or_default(),
                        c.metadata.name.as_deref().unwrap_or_default()
                    );
                    Some((key, c.spec.chart?))
                })
                .collect();
            releases_and_workloads(client, &mut facts).await?;
            Ok(facts)
        })
    }

    fn cluster_pods(&self, limit: usize) -> Answer<'_, ClusterPods> {
        Box::pin(async move { wide::cluster_pods(self.kube(), limit, self.deadline).await })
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
        namespace: &'a str,
    ) -> Answer<'a, Option<Table>> {
        bounded(self.deadline, async move {
            names::namespace(namespace)?;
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

    fn list_raw<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, RawList> {
        bounded(self.deadline, async move {
            names::optional_namespace(namespace)?;
            objects::list_raw(self.kube(), resource, namespace).await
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
            names::namespace(&service.namespace)?;
            names::name(&service.name)?;
            let request = http::Request::get(proxy_path(service, path_and_query)?)
                .header(http::header::ACCEPT, "application/json")
                .body(Vec::new())
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            Ok(self.kube().request_text(request).await?)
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

/// The `spec.version` of k3s `HelmChart` objects that name one, by `namespace/name`.
/// The `HelmChart` objects RKE2 deploys from its own charts, as `namespace/name` → chart URL.
fn rke2_packaged(charts: &[HelmChart]) -> BTreeMap<String, String> {
    charts
        .iter()
        .filter_map(|c| {
            let annotations = c.metadata.annotations.as_ref()?;
            if annotations
                .get("rke2.cattle.io/inject-cluster-config")
                .map(String::as_str)
                != Some("true")
            {
                return None;
            }
            Some((
                format!(
                    "{}/{}",
                    c.metadata.namespace.as_deref().unwrap_or_default(),
                    c.metadata.name.as_deref().unwrap_or_default()
                ),
                annotations
                    .get("helm.cattle.io/chart-url")
                    .cloned()
                    .unwrap_or_default(),
            ))
        })
        .collect()
}

/// The labels of each `HelmChart`, by `namespace/name`.
fn chart_labels(charts: &[HelmChart]) -> BTreeMap<String, BTreeMap<String, String>> {
    charts
        .iter()
        .map(|c| {
            let key = format!(
                "{}/{}",
                c.metadata.namespace.as_deref().unwrap_or_default(),
                c.metadata.name.as_deref().unwrap_or_default()
            );
            (key, c.metadata.labels.clone().unwrap_or_default())
        })
        .collect()
}

fn chart_versions(charts: &[HelmChart]) -> BTreeMap<String, String> {
    charts
        .iter()
        .filter_map(|c| {
            let version = c.spec.version.as_deref()?;
            Some((
                format!(
                    "{}/{}",
                    c.metadata.namespace.as_deref().unwrap_or_default(),
                    c.metadata.name.as_deref().unwrap_or_default()
                ),
                version.to_owned(),
            ))
        })
        .filter(|(_, version)| !version.is_empty())
        .collect()
}

/// Helm releases (from release Secrets' labels, never decoded) and workload labels, for
/// capability detection.
async fn releases_and_workloads(
    client: &kube::Client,
    facts: &mut ClusterFacts,
) -> Result<(), ClusterError> {
    let c = || client.clone();
    let helm_label = ListParams::default().labels("owner=helm");
    let (helm_secrets, deployments, stateful_sets, daemon_sets) = futures_util::join!(
        async {
            match Api::<Secret>::all(c()).list_metadata(&helm_label).await {
                Ok(list) => Ok(Listed::Items(
                    list.items.into_iter().map(|o| o.metadata).collect(),
                )),
                Err(error) => refusal(error, "secrets"),
            }
        },
        list_metadata(Api::<Deployment>::all(c()), "deployments.apps"),
        list_metadata(Api::<StatefulSet>::all(c()), "statefulsets.apps"),
        list_metadata(Api::<DaemonSet>::all(c()), "daemonsets.apps"),
    );
    let mut secrets = Vec::new();
    take(helm_secrets?, &mut secrets, &mut facts.unreadable);
    let mut marks = BTreeMap::new();
    for (kind, listed) in [
        ("Deployment", deployments?),
        ("StatefulSet", stateful_sets?),
        ("DaemonSet", daemon_sets?),
    ] {
        let mut metas = Vec::new();
        take(listed, &mut metas, &mut facts.unreadable);
        for meta in &metas {
            note_release(&mut marks, meta);
        }
        facts.workload_labels.extend(
            metas
                .into_iter()
                .map(|m| (kind.to_owned(), m.labels.unwrap_or_default())),
        );
    }
    facts.helm_releases = helm_releases(secrets, &marks);
    Ok(())
}

/// What the workloads of a Helm release say about it.
#[derive(Default)]
struct ReleaseMarks {
    charts: Vec<ChartLabel>,
    tool: Tool,
}

/// Records, by `namespace/release`, the chart and the tool the workload's labels name.
fn note_release(marks: &mut BTreeMap<String, ReleaseMarks>, meta: &ObjectMeta) {
    let annotations = meta.annotations.as_ref();
    let (Some(name), Some(namespace)) = (
        label(annotations, HELM_RELEASE_NAME_ANNOTATION),
        label(annotations, HELM_RELEASE_NAMESPACE_ANNOTATION),
    ) else {
        return;
    };
    let entry = marks.entry(format!("{namespace}/{name}")).or_default();
    if let Some(chart) = label(meta.labels.as_ref(), HELM_CHART_LABEL).and_then(parse_chart_label)
        && !entry.charts.contains(&chart)
    {
        entry.charts.push(chart);
    }
    if let Some(tool @ (Tool::ArgoCd | Tool::Flux)) = detect_tool(meta) {
        entry.tool = tool;
    }
}

/// The Helm releases, by `namespace/release`, from the labels of the release Secrets: each
/// release's newest revision, without the ones that were uninstalled and kept. A Secret's value
/// is never read.
fn helm_releases(
    secrets: Vec<ObjectMeta>,
    marks: &BTreeMap<String, ReleaseMarks>,
) -> BTreeMap<String, HelmRelease> {
    let mut releases = BTreeMap::new();
    for meta in secrets {
        let Some(labels) = meta.labels else { continue };
        let Some(name) = labels.get("name") else {
            continue;
        };
        let key = format!("{}/{name}", meta.namespace.unwrap_or_default());
        let revision = labels
            .get("version")
            .and_then(|v| v.parse().ok())
            .unwrap_or_default();
        if releases
            .get(&key)
            .is_some_and(|known: &HelmRelease| known.revision >= revision)
        {
            continue;
        }
        let found = marks.get(&key);
        releases.insert(
            key,
            HelmRelease {
                status: labels.get("status").cloned().unwrap_or_default(),
                revision,
                charts: found.map_or_else(Vec::new, |m| m.charts.clone()),
                tool: found.map_or_else(Tool::default, |m| m.tool),
            },
        );
    }
    releases.retain(|_, release| release.status != "uninstalled");
    releases
}

/// The releases helm-controller makes for the `HelmChart`s: one named like the object, in its
/// `targetNamespace`, or in the object's namespace without one.
fn helm_controller_releases(charts: &[HelmChart]) -> BTreeSet<String> {
    charts
        .iter()
        .map(|c| {
            let namespace = c
                .spec
                .target_namespace
                .as_deref()
                .or(c.metadata.namespace.as_deref())
                .unwrap_or_default();
            format!(
                "{namespace}/{}",
                c.metadata.name.as_deref().unwrap_or_default()
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(namespace: &str, name: &str, version: &str, status: &str) -> ObjectMeta {
        ObjectMeta {
            namespace: Some(namespace.to_owned()),
            labels: Some(BTreeMap::from([
                ("owner".to_owned(), "helm".to_owned()),
                ("name".to_owned(), name.to_owned()),
                ("version".to_owned(), version.to_owned()),
                ("status".to_owned(), status.to_owned()),
            ])),
            ..ObjectMeta::default()
        }
    }

    fn workload(namespace: &str, release: &str, chart: &str) -> ObjectMeta {
        ObjectMeta {
            annotations: Some(BTreeMap::from([
                (HELM_RELEASE_NAME_ANNOTATION.to_owned(), release.to_owned()),
                (
                    HELM_RELEASE_NAMESPACE_ANNOTATION.to_owned(),
                    namespace.to_owned(),
                ),
            ])),
            labels: Some(BTreeMap::from([(
                HELM_CHART_LABEL.to_owned(),
                chart.to_owned(),
            )])),
            ..ObjectMeta::default()
        }
    }

    #[test]
    fn a_release_is_its_newest_revision_with_the_chart_its_workloads_name() {
        let mut marks = BTreeMap::new();
        note_release(&mut marks, &workload("shop", "web", "nginx-18.2.0"));
        let releases = helm_releases(
            vec![
                record("shop", "web", "1", "superseded"),
                record("shop", "web", "2", "deployed"),
                record("shop", "gone", "1", "uninstalled"),
            ],
            &marks,
        );
        let web = &releases["shop/web"];
        assert_eq!((web.status.as_str(), web.revision), ("deployed", 2));
        assert_eq!(web.chart("web").map(|c| c.name.as_str()), Some("nginx"));
        assert_eq!(web.tool, Tool::Helm);
        assert!(!releases.contains_key("shop/gone"));
    }

    #[test]
    fn a_release_with_dependencies_keeps_every_chart_and_names_none_it_cannot_tell() {
        let mut marks = BTreeMap::new();
        note_release(
            &mut marks,
            &workload("sec", "runtime", "falcosidekick-0.14.1"),
        );
        note_release(&mut marks, &workload("sec", "runtime", "falco-9.2.1"));
        let releases = helm_releases(vec![record("sec", "runtime", "1", "deployed")], &marks);
        let runtime = &releases["sec/runtime"];
        assert_eq!(runtime.charts.len(), 2);
        assert_eq!(runtime.chart("runtime"), None);
        assert_eq!(
            runtime.chart("falco").map(|c| c.version.as_str()),
            Some("9.2.1")
        );
    }

    #[test]
    fn a_release_a_gitops_tool_applies_names_that_tool() {
        let mut meta = workload("apps", "api", "api-1.0.0");
        meta.labels
            .get_or_insert_default()
            .insert("helm.toolkit.fluxcd.io/name".to_owned(), "api".to_owned());
        let mut marks = BTreeMap::new();
        note_release(&mut marks, &meta);
        let releases = helm_releases(vec![record("apps", "api", "3", "deployed")], &marks);
        assert_eq!(releases["apps/api"].tool, Tool::Flux);
    }

    #[test]
    fn helm_controller_releases_live_in_the_target_namespace() {
        let charts: Vec<HelmChart> = serde_json::from_value(serde_json::json!([
            {"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
             "metadata": {"name": "traefik", "namespace": "kube-system"},
             "spec": {"chart": "traefik", "targetNamespace": "traefik"}},
            {"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
             "metadata": {"name": "coredns", "namespace": "kube-system"},
             "spec": {"chart": "coredns"}},
        ]))
        .unwrap();
        assert_eq!(
            helm_controller_releases(&charts),
            BTreeSet::from([
                "traefik/traefik".to_owned(),
                "kube-system/coredns".to_owned()
            ])
        );
    }

    #[tokio::test]
    async fn dropped_stdin_reaches_the_reader_as_end_of_file() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (mut reader, writer) = tokio::io::simplex(64);
        let mut stdin = Stdin(writer);
        stdin.write_all(b"kubeconfig").await.unwrap();
        drop(stdin);
        let mut read = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            reader.read_to_end(&mut read),
        )
        .await
        .expect("end of file")
        .unwrap();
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

    #[test]
    fn a_chart_keeps_its_version_and_a_gateway_class_its_controller() {
        let charts: Vec<HelmChart> = serde_json::from_value(serde_json::json!([
            {"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
             "metadata": {"name": "traefik", "namespace": "kube-system"},
             "spec": {"chart": "traefik", "version": "34.2.0"}},
            {"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
             "metadata": {"name": "bare", "namespace": "kube-system"},
             "spec": {"chartContent": "H4sI"}}
        ]))
        .unwrap();
        let versions = chart_versions(&charts);
        assert_eq!(
            versions.get("kube-system/traefik").map(String::as_str),
            Some("34.2.0")
        );
        assert!(!versions.contains_key("kube-system/bare"));
        let class: GatewayClass = serde_json::from_value(serde_json::json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "GatewayClass",
            "metadata": {"name": "traefik"},
            "spec": {"controllerName": "traefik.io/gateway-controller"}
        }))
        .unwrap();
        assert_eq!(class.spec.controller_name, "traefik.io/gateway-controller");
    }

    #[test]
    fn only_charts_rke2_marks_as_its_own_count_as_rke2_packaged() {
        let chart = |name: &str, annotations: serde_json::Value| -> HelmChart {
            serde_json::from_value(serde_json::json!({
                "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                "metadata": {"name": name, "namespace": "kube-system", "annotations": annotations},
                "spec": {"chartContent": "H4sI"}
            }))
            .unwrap()
        };
        let charts = [
            chart(
                "rke2-metrics-server",
                serde_json::json!({
                    "rke2.cattle.io/inject-cluster-config": "true",
                    "helm.cattle.io/chart-url": "https://rke2-charts.rancher.io/assets/rke2-metrics-server/rke2-metrics-server-3.12.200.tgz"
                }),
            ),
            chart("rke2-traefik", serde_json::json!({})),
        ];
        let packaged = rke2_packaged(&charts);
        assert_eq!(
            packaged
                .get("kube-system/rke2-metrics-server")
                .map(String::as_str),
            Some(
                "https://rke2-charts.rancher.io/assets/rke2-metrics-server/rke2-metrics-server-3.12.200.tgz"
            )
        );
        assert!(!packaged.contains_key("kube-system/rke2-traefik"));
    }

    /// How an exec ends when the kubelet sends this status.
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
