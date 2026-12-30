//! An in-memory [`Cluster`] for tests: fixed objects, and refusals that can be switched on at
//! any time, as when a cluster administrator removes a person's rights.
//!
//! It stores and patches objects as the wire JSON kube-apiserver answers, as the real one does: a
//! `Value` here is an edge, the object on the wire.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use k8s_openapi::api::apps::v1::{
    ControllerRevision, DaemonSet, Deployment, ReplicaSet, StatefulSet,
};
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    ConfigMap, Namespace, Node, PersistentVolumeClaim, Pod, ResourceQuota, Secret, Service,
};
use k8s_openapi::api::events::v1::Event;
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::api::storage::v1::StorageClass;
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port carries objects of any kind as on the wire"
)]
use kube::api::DynamicObject;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use zeabur_core::problem::{Denied, Status, StatusCause, StatusDetails};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::table::{Table, TableColumnDefinition};

mod files;
mod kind_schemas;
mod rbac;

pub use files::{MemoryFiles, MemoryNode};

use crate::kind_schema::{GroupVersionKind, KindSchema};
use crate::objects::{AccessRule, AccessRules, ResourceRef, ServedResource, hide_metadata};
use crate::port::{
    Answer, Cluster, ClusterError, ClusterEvents, ClusterPods, ClusterWorkloads, EachObject,
    ExecRequest, ExecSession, ExecStream, ExitStatus, Identity, IssuedToken, LogLines, LogOptions,
    NamespaceObjects, ObjectStates, ObjectTarget, Preconditions, RawList, SecretSummary,
    ServicePort, TerminalSize, WriteBody, WriteRequest, Written,
};

/// What the in-memory cluster holds.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each switch turns on one independent behaviour of the cluster"
)]
#[expect(
    clippy::disallowed_types,
    reason = "objects of any kind, as kube-apiserver stores them"
)]
pub struct State {
    /// The kubeconfig's name for the cluster ([`Cluster::kubeconfig_name`]); empty: none.
    pub name: String,
    /// The person's identity.
    pub identity: Identity,
    /// Namespaces.
    pub namespaces: Vec<Namespace>,
    /// Objects per namespace.
    pub objects: BTreeMap<String, NamespaceObjects>,
    /// Events per namespace.
    pub events: BTreeMap<String, Vec<Event>>,
    /// Logs per `namespace/pod`, or per `namespace/pod/container` for one container of it; a pod
    /// among `objects` without one has written nothing yet.
    pub logs: BTreeMap<String, String>,
    /// Logs of the run before the last restart, per `namespace/pod`; a pod with a log but none
    /// here has not restarted, and asking for its previous run is refused as the kubelet does.
    pub previous_logs: BTreeMap<String, String>,
    /// Secret values per `namespace/name`.
    pub secret_values: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    /// Kubernetes server version.
    pub version: String,
    /// The body of `/readyz?verbose`; empty answers three passing checks. Refused with `403`
    /// when `forbidden_resources` holds `/readyz`.
    pub readyz: String,
    /// When set, every call is refused with `403 Forbidden`.
    pub forbid_everything: bool,
    /// When set, every call is refused with `429 Too Many Requests` and a `Retry-After` of this
    /// many seconds, as API Priority and Fairness answers under load [k8s-apf].
    ///
    /// [k8s-apf]: https://kubernetes.io/docs/concepts/cluster-administration/flow-control/
    pub busy: Option<u32>,
    /// Resources (`nodes.metrics.k8s.io`) whose lists never answer, as an aggregated API whose
    /// backend kube-apiserver cannot reach.
    pub hanging: BTreeSet<String>,
    /// Namespaces whose objects are refused with `403 Forbidden`.
    pub forbidden_namespaces: BTreeSet<String>,
    /// Namespaces whose objects kube-apiserver fails to read, with `500 Internal Server Error`.
    pub failing_namespaces: BTreeSet<String>,
    /// How many single objects were read by name.
    pub object_reads: usize,
    /// How many times a Secret's values were read.
    pub secret_reads: usize,
    /// Nodes.
    pub nodes: Vec<Node>,
    /// Resources served besides the built-in kinds ([`builtin_resources`]), such as custom
    /// resources or `metrics.k8s.io`.
    pub served: Vec<ServedResource>,
    /// Failure returned by API discovery, independent of namespace reads.
    pub discovery_error: Option<ClusterError>,
    /// Objects of the resources in `served`, as JSON with `apiVersion` and `kind`.
    ///
    /// Edge: objects of any kind, as kube-apiserver stores them.
    pub dynamic: Vec<DynamicObject>,
    /// The definitions of custom kinds, whose schemas [`Cluster::kind_schema`] answers.
    pub definitions: Vec<CustomResourceDefinition>,
    /// The `additionalPrinterColumns` of a served custom resource's CRD, by resource key
    /// (`widgets.example.com`); a resource not here has none, and its Table shows `Age`.
    pub printer_columns: BTreeMap<String, Vec<PrinterColumn>>,
    /// Cluster-wide reads refused with `403 Forbidden`, by resource as [`ResourceRef::key`]
    /// names it: `nodes`, `pods`, `nodes.metrics.k8s.io`, `events.events.k8s.io`,
    /// `plans.upgrade.cattle.io`; or by path, `/openapi/v3`.
    pub forbidden_resources: BTreeSet<String>,
    /// Reads refused with `403 Forbidden` in every namespace, by resource as
    /// [`ResourceRef::key`] names it (`secrets`, `httproutes.gateway.networking.k8s.io`): a
    /// namespace's objects leave them out and name them in `unreadable`. `secrets` also refuses
    /// a Secret's values.
    pub forbidden_in_namespaces: BTreeSet<String>,
    /// Reads that kube-apiserver answers with `503 Service Unavailable`, as `verb resource`
    /// (`list pods`, `get persistentvolumes`).
    pub broken: BTreeSet<String>,
    /// When set, a list and a read of one object are refused with `403 Forbidden` unless their
    /// right is here, as `verb resource` (`get
    /// customresourcedefinitions.apiextensions.k8s.io`).
    pub granted_reads: Option<BTreeSet<String>>,
    /// Every write that was persisted (not dry runs), in order.
    pub writes: Vec<WriteRequest>,
    /// How many dry-run writes were made.
    pub dry_runs: usize,
    /// Every dry run that passed, in order.
    pub tried: Vec<WriteRequest>,
    /// Refuses a new object, dry run or not, in a namespace that is not in
    /// [`State::namespaces`], as kube-apiserver's `NamespaceLifecycle` admission does. Off by
    /// default: many fixtures hold objects in namespaces they do not list.
    pub namespace_lifecycle: bool,
    /// Objects whose writes are refused with `403 Forbidden`, as `kind/name`, or as
    /// `patch kind/name` for those that change one that exists.
    pub forbidden_writes: BTreeSet<String>,
    /// Objects whose writes, dry runs included, admission refuses after the person's rights
    /// allowed them, as `kind/name`, with kube-apiserver's answer: a quota's `403` or a
    /// webhook's `400` or `403`.
    pub admission_refusals: BTreeMap<String, Status>,
    /// Admission refusals scoped to a full target when kind and name are ambiguous.
    pub target_admission_refusals: BTreeMap<ObjectTarget, Status>,
    /// Creates that admission refuses, dry runs included, by kind, with kube-apiserver's answer.
    pub create_refusals: BTreeMap<String, Status>,
    /// The `Warning` headers kube-apiserver sends with each write of an object, dry runs
    /// included, as `kind/name`.
    pub write_warnings: BTreeMap<String, Vec<String>>,
    /// Objects whose dry run passes but whose write is refused, as `kind/name`, with
    /// kube-apiserver's answer: what changed in the cluster between the two.
    pub write_refusals: BTreeMap<String, Status>,
    /// Another writer's object to store just before the next real write, by kind/name.
    pub before_writes: BTreeMap<String, Value>,
    /// Dynamic objects a controller writes the status of right after each read, as `kind/name`:
    /// every read leaves the object with the next `resourceVersion`.
    pub status_writers: BTreeSet<String>,
    /// `ResourceQuotas` per namespace.
    pub resource_quotas: BTreeMap<String, Vec<ResourceQuota>>,
    /// ReplicaSets per namespace.
    pub replica_sets: BTreeMap<String, Vec<ReplicaSet>>,
    /// `ControllerRevisions` per namespace.
    pub controller_revisions: BTreeMap<String, Vec<ControllerRevision>>,
    /// `StorageClasses`; `None` when listing them is refused.
    pub storage_classes: Option<Vec<StorageClass>>,
    /// How many `metadata.uid` values creations were given.
    pub uids: u64,
    /// How many names were made from a `metadata.generateName`.
    pub generated_names: u64,
    /// Pods, as `namespace/pod`, in which running a command is refused with `403 Forbidden`.
    pub exec_refused: BTreeSet<String>,
    /// Where a port-forward to a pod's port, as `namespace/pod:port`, connects on this machine.
    pub forwards: BTreeMap<String, std::net::SocketAddr>,
    /// Pods, as `namespace/pod`, whose image has no shell, as a distroless image; their ephemeral
    /// containers have one.
    pub without_shell: BTreeSet<String>,
    /// The files of each pod, by `namespace/pod`, which [`Cluster::stream`] reads and writes. A
    /// pod of `without_shell` has no `tar` either, but in its ephemeral containers.
    pub files: BTreeMap<String, MemoryFiles>,
    /// What a command [`Cluster::stream`] runs in a pod writes before it exits with 0, in place of
    /// the pod's `files`: by `namespace/pod command with arguments`, else by `namespace/pod`.
    pub stream_output: BTreeMap<String, Vec<u8>>,
    /// What such a command first writes to standard error, by the same keys; it then exits with 1.
    pub stream_error: BTreeMap<String, Vec<u8>>,
    /// Every command [`Cluster::stream`] ran, as `namespace/pod/container` and its arguments.
    pub streams: Vec<(String, Vec<String>)>,
    /// Every terminal size a [`Cluster::exec`] session was given, in order.
    pub terminal_sizes: Vec<TerminalSize>,
    /// The command of every [`Cluster::exec`] session that started, in order.
    pub execs: Vec<Vec<String>>,
    /// Every command [`Cluster::run`] ran, in order, with what it was given on standard input.
    pub runs: Vec<Run>,
    /// The `ephemeralcontainers` subresource is not served (`404`), as on a cluster that has
    /// ephemeral containers turned off.
    pub without_ephemeral_containers: bool,
    /// What each Service answers through the service proxy, by `namespace/name:port`; a Service
    /// not here does not exist (`404`).
    pub proxied: BTreeMap<String, ProxyAnswer>,
    /// What each Service answers in text that is not one JSON document (the log store's JSON
    /// lines), by `namespace/name:port`; asked before [`State::proxied`].
    pub proxied_text: BTreeMap<String, ProxyTextAnswer>,
    /// Every path and query asked of a Service through the proxy, as
    /// `namespace/name:port/path?query`, in order.
    pub proxy_requests: Vec<String>,
    /// What a `SelfSubjectRulesReview` answers in a namespace, instead of rules that follow the
    /// refusals above; `None`: the review fails with `500`.
    pub access_rules: BTreeMap<String, Option<AccessRules>>,
    /// Every cluster-wide `SelfSubjectAccessReview` (one without a namespace) answers no, and
    /// creating a Namespace is refused.
    pub cluster_wide_denied: bool,
    /// Rights every `SelfSubjectAccessReview` answers no to, as `verb resource` (`create
    /// pods/exec`); the calls themselves are not refused, as on a cluster that checks fewer
    /// verbs.
    pub refused_rights: BTreeSet<String>,
    /// Namespaces whose access review fails, or the empty name for cluster-wide checks.
    pub failed_reviews: BTreeSet<String>,
    /// Override self access reviews for one test cluster.
    pub review: Option<for<'a> fn(&'a Denied) -> Answer<'a, bool>>,
    /// The cluster's clock, Unix seconds, from which an issued token's expiry is counted.
    pub now: i64,
    /// The longest a token kube-apiserver issues may last, in seconds
    /// (`--service-account-max-token-expiration`); `None`: as long as asked.
    pub max_token_seconds: Option<i64>,
    /// Every token issued, as `namespace/name` of its ServiceAccount and the seconds asked for.
    pub issued_tokens: Vec<(String, i64)>,
}

/// A column a CRD declares in `additionalPrinterColumns`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrinterColumn {
    /// The heading.
    pub name: String,
    /// The OpenAPI type of its cells.
    pub type_: String,
    /// The path of its value: field names, `[*]` and `[?(@.field == "value")]` (see
    /// [`json_path`]).
    pub json_path: String,
    /// `0` for a column `kubectl get` prints.
    pub priority: i32,
}

/// The Table rendering of `items`, as kube-apiserver renders a custom resource: `Name`, then
/// `columns`, or `Age` when there are none. A `date` cell is the time since it, against `now`.
///
/// Edge: the objects are of any kind, and a printer column holds any JSON.
#[expect(
    clippy::disallowed_types,
    reason = "the objects are of any kind, and a printer column holds any JSON"
)]
fn render_table(items: &[DynamicObject], columns: &[PrinterColumn], now: i64) -> Table {
    let age = [PrinterColumn {
        name: "Age".to_owned(),
        type_: "date".to_owned(),
        json_path: ".metadata.creationTimestamp".to_owned(),
        priority: 0,
    }];
    let columns = if columns.is_empty() {
        &age[..]
    } else {
        columns
    };
    let mut column_definitions = vec![TableColumnDefinition {
        name: "Name".to_owned(),
        type_: "string".to_owned(),
        format: "name".to_owned(),
        ..TableColumnDefinition::default()
    }];
    column_definitions.extend(columns.iter().map(|c| TableColumnDefinition {
        name: c.name.clone(),
        type_: c.type_.clone(),
        priority: c.priority,
        ..TableColumnDefinition::default()
    }));
    let rows = items
        .iter()
        .map(|item| {
            let value = serde_json::to_value(item).unwrap_or_default();
            let mut cells = vec![Some(item.metadata.name.clone().unwrap_or_default())];
            cells.extend(columns.iter().map(|column| {
                let found = json_path(&value, &column.json_path)?;
                match found {
                    Value::String(text) if column.type_ == "date" => {
                        let at = text.parse::<k8s_openapi::jiff::Timestamp>().ok()?;
                        Some(human_duration(now.saturating_sub(at.as_second())))
                    }
                    Value::String(text) => Some(text.clone()),
                    Value::Null => None,
                    other @ (Value::Bool(_)
                    | Value::Number(_)
                    | Value::Array(_)
                    | Value::Object(_)) => Some(other.to_string()),
                }
            }));
            crate::objects::table_row(item.metadata.clone(), cells)
        })
        .collect();
    Table {
        column_definitions,
        rows,
    }
}

/// The value at `path` in `value`, for the JSON paths printer columns use: `.field`, `[*]`,
/// `[?(@.field == "value")]`. A list gives its first match, as kube-apiserver prints a column.
///
/// Edge: a printer column names a path into an object of any kind.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a printer column names a path into an object of any kind"
)]
fn json_path<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    let mut at = value;
    let mut rest = path;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[*]") {
            at = at.get(0)?;
            rest = after;
        } else if let Some(after) = rest.strip_prefix("[?(@.") {
            let (filter, after) = after.split_once(")]")?;
            let (field, wanted) = filter.split_once("==")?;
            let wanted = wanted.trim().trim_matches('"');
            at = at
                .as_array()?
                .iter()
                .find(|item| item.get(field.trim()).and_then(Value::as_str) == Some(wanted))?;
            rest = after;
        } else {
            let after = rest.strip_prefix('.')?;
            let end = after.find(['.', '[']).unwrap_or(after.len());
            let (field, next) = after.split_at_checked(end)?;
            at = at.get(field)?;
            rest = next;
        }
    }
    Some(at)
}

/// `seconds` as `kubectl get` prints an age: `45s`, `12m`, `5h`, `3d`.
fn human_duration(seconds: i64) -> String {
    match seconds.max(0) {
        s @ 0..120 => format!("{s}s"),
        s @ 120..10_800 => format!("{}m", s / 60),
        s @ 10_800..172_800 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// A command [`Cluster::run`] ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// `namespace/pod`.
    pub pod: String,
    /// The container.
    pub container: String,
    /// The command.
    pub command: Vec<String>,
    /// What it read on standard input.
    pub input: Vec<u8>,
}

/// How a Service answers a `GET` through the service proxy: from the path and query, its JSON,
/// or the status kube-apiserver passes on (`403` for a refused proxy, `503` when the Service has
/// no ready endpoint).
///
/// Edge: a proxied Service answers free-form JSON.
#[expect(
    clippy::disallowed_types,
    reason = "a proxied Service answers free-form JSON"
)]
pub type ProxyAnswer = fn(&str) -> Result<Value, Status>;

/// [`ProxyAnswer`] for a body that is text.
pub type ProxyTextAnswer = fn(&str) -> Result<String, Status>;

/// A [`Cluster`] whose answers come from a [`State`] the test controls.
#[derive(Debug, Clone, Default)]
pub struct MemoryCluster {
    state: Arc<Mutex<State>>,
    /// Sent after every write and [`MemoryCluster::update`], for [`Cluster::watch_object`].
    changed: tokio::sync::watch::Sender<()>,
}

fn unavailable() -> Status {
    Status::new(503, "ServiceUnavailable", "etcdserver: leader changed")
}

fn forbidden(what: &str) -> ClusterError {
    ClusterError::Status(Status::new(
        403,
        "Forbidden",
        format!("{what} is forbidden"),
    ))
}

fn not_found(what: &str) -> ClusterError {
    ClusterError::Status(Status::new(404, "NotFound", format!("{what} not found")))
}

/// The built-in kinds the in-memory cluster serves from [`State`]'s typed fields.
#[must_use]
pub fn builtin_resources() -> Vec<ServedResource> {
    let r = |group: &str, resource: &str, kind: &str, namespaced: bool| ServedResource {
        verbs: [
            "create", "delete", "get", "list", "patch", "update", "watch",
        ]
        .map(str::to_owned)
        .to_vec(),
        ..ServedResource::readable(group, "v1", resource, kind, namespaced)
    };
    vec![
        r("", "configmaps", "ConfigMap", true),
        r("", "namespaces", "Namespace", false),
        r("", "nodes", "Node", false),
        r("", "persistentvolumeclaims", "PersistentVolumeClaim", true),
        r("", "pods", "Pod", true),
        r("", "secrets", "Secret", true),
        r("", "serviceaccounts", "ServiceAccount", true),
        r("", "services", "Service", true),
        r("apps", "daemonsets", "DaemonSet", true),
        r("apps", "deployments", "Deployment", true),
        r("apps", "statefulsets", "StatefulSet", true),
        r("batch", "cronjobs", "CronJob", true),
        r("batch", "jobs", "Job", true),
        r("events.k8s.io", "events", "Event", true),
        r("networking.k8s.io", "ingresses", "Ingress", true),
        r(
            "networking.k8s.io",
            "networkpolicies",
            "NetworkPolicy",
            true,
        ),
    ]
}

/// Edge: the generic read path answers objects of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "the generic read path answers objects of any kind"
)]
fn to_dynamic<T: Serialize>(object: &T) -> Result<DynamicObject, ClusterError> {
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .map_err(|e| ClusterError::Decode(e.to_string()))
}

/// Edge: the generic read path answers objects of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "the generic read path answers objects of any kind"
)]
fn all<T: Serialize>(items: &[T]) -> Result<Vec<DynamicObject>, ClusterError> {
    items.iter().map(to_dynamic).collect()
}

/// The objects of `namespace` (every namespace when `None`) in a map of objects per namespace.
///
/// Edge: the generic read path answers objects of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "the generic read path answers objects of any kind"
)]
fn in_namespace<T: Serialize>(
    objects: &BTreeMap<String, Vec<T>>,
    namespace: Option<&str>,
) -> Result<Vec<DynamicObject>, ClusterError> {
    objects
        .iter()
        .filter(|(ns, _)| namespace.is_none_or(|n| n == ns.as_str()))
        .flat_map(|(_, items)| items)
        .map(to_dynamic)
        .collect()
}

impl State {
    /// Refuses `right`, a `verb resource`, when [`State::granted_reads`] leaves it out, and fails
    /// it when [`State::broken`] has it.
    fn granted(&self, right: &str) -> Result<(), ClusterError> {
        if self.broken.contains(right) {
            return Err(ClusterError::Status(unavailable()));
        }
        match &self.granted_reads {
            Some(granted) if !granted.contains(right) => Err(forbidden(right)),
            Some(_) | None => Ok(()),
        }
    }

    fn listed(
        &self,
        namespace: &str,
        workloads_only: bool,
    ) -> Result<NamespaceObjects, ClusterError> {
        let mut objects =
            self.objects
                .get(namespace)
                .cloned()
                .unwrap_or_else(|| NamespaceObjects {
                    namespace: namespace.to_owned(),
                    ..NamespaceObjects::default()
                });
        objects.replica_sets = self
            .replica_sets
            .get(namespace)
            .into_iter()
            .flatten()
            .map(|set| set.metadata.clone())
            .collect();
        let mut readable = 0;
        let mut listed = |resource: &str| -> Result<bool, ClusterError> {
            let allowed = self.granted(&format!("list {resource}")).and_then(|()| {
                if self.forbidden_in_namespaces.contains(resource) {
                    Err(forbidden(resource))
                } else {
                    Ok(())
                }
            });
            if let Err(error) = allowed {
                let (plural, group) = resource.split_once('.').unwrap_or((resource, ""));
                let request = Denied::new("list", group, plural, Some(namespace), None);
                objects.unreadable.push(error.into_unreadable(request)?);
                return Ok(false);
            }
            readable += 1;
            Ok(true)
        };
        if !listed("deployments.apps")? {
            objects.deployments.clear();
        }
        if !listed("statefulsets.apps")? {
            objects.stateful_sets.clear();
        }
        if !listed("daemonsets.apps")? {
            objects.daemon_sets.clear();
        }
        if !listed("jobs.batch")? {
            objects.jobs.clear();
        }
        if !listed("cronjobs.batch")? {
            objects.cron_jobs.clear();
        }
        if !listed("pods")? {
            objects.pods.clear();
        }
        if !listed("replicasets.apps")? {
            objects.replica_sets.clear();
        }
        if workloads_only || !listed("services")? {
            objects.services.clear();
        }
        if workloads_only || !listed("configmaps")? {
            objects.config_maps.clear();
        }
        if workloads_only || !listed("secrets")? {
            objects.secrets.clear();
        }
        if workloads_only || !listed("persistentvolumeclaims")? {
            objects.persistent_volume_claims.clear();
        }
        if workloads_only || !listed("ingresses.networking.k8s.io")? {
            objects.ingresses.clear();
        }
        if workloads_only || !listed("horizontalpodautoscalers.autoscaling")? {
            objects.horizontal_pod_autoscalers.clear();
        }
        if workloads_only || !listed("poddisruptionbudgets.policy")? {
            objects.pod_disruption_budgets.clear();
        }
        if workloads_only || !listed("httproutes.gateway.networking.k8s.io")? {
            objects.http_routes.clear();
        }
        crate::adapter::all_refused(objects, readable)
    }

    /// A controller writes the status of `what` (`kind/name`) when it is one of
    /// [`State::status_writers`]: the stored object gets the next `resourceVersion`.
    fn write_status(&mut self, what: &str, resource: &ResourceRef, name: &str) {
        if !self.status_writers.contains(what) {
            return;
        }
        let Some(stored) = self.dynamic.iter_mut().find(|o| {
            o.types.as_ref().is_some_and(|t| t.kind == resource.kind)
                && o.metadata.name.as_deref() == Some(name)
        }) else {
            return;
        };
        let next = stored
            .metadata
            .resource_version
            .as_deref()
            .and_then(|v| v.parse::<u64>().ok())
            .map_or(1, |v| v.saturating_add(1));
        stored.metadata.resource_version = Some(next.to_string());
    }

    /// What admission answers a write of `what` (`kind/name`), dry run or not.
    fn refusal(&self, what: &str, dry_run: bool) -> Option<Status> {
        self.admission_refusals
            .get(what)
            .or_else(|| (!dry_run).then(|| self.write_refusals.get(what)).flatten())
            .cloned()
    }

    /// The typed objects of `resource` in one namespace's objects.
    ///
    /// Edge: the generic read path answers objects of any kind.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "the generic read path answers objects of any kind"
    )]
    fn builtin_in(
        &self,
        resource: &ResourceRef,
        objects: &NamespaceObjects,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        Ok(
            match (resource.group.as_str(), resource.resource.as_str()) {
                ("", "configmaps") => all(&objects.config_maps)?,
                ("", "persistentvolumeclaims") => all(&objects.persistent_volume_claims)?,
                ("", "pods") => all(&objects.pods)?,
                ("", "services") => all(&objects.services)?,
                ("", "secrets") => {
                    let mut out = Vec::new();
                    for summary in &objects.secrets {
                        let mut object = to_dynamic(&summary.secret)?;
                        let key = format!(
                            "{}/{}",
                            objects.namespace,
                            summary.secret.metadata.name.as_deref().unwrap_or_default()
                        );
                        // The values as kube-apiserver returns them (base64); hidden on the way
                        // out.
                        let data: serde_json::Map<String, Value> = self
                            .secret_values
                            .get(&key)
                            .into_iter()
                            .flatten()
                            .map(|(k, v)| {
                                (
                                    k.clone(),
                                    Value::String(String::from_utf8_lossy(v).into_owned()),
                                )
                            })
                            .collect();
                        if !data.is_empty() {
                            object
                                .data
                                .as_object_mut()
                                .map(|o| o.insert("data".to_owned(), Value::Object(data)));
                        }
                        out.push(object);
                    }
                    out
                }
                ("apps", "daemonsets") => all(&objects.daemon_sets)?,
                ("apps", "deployments") => all(&objects.deployments)?,
                ("apps", "statefulsets") => all(&objects.stateful_sets)?,
                ("batch", "cronjobs") => all(&objects.cron_jobs)?,
                ("batch", "jobs") => all(&objects.jobs)?,
                ("networking.k8s.io", "ingresses") => all(&objects.ingresses)?,
                _ => Vec::new(),
            },
        )
    }

    /// Every object of `resource`, built-in or dynamic, in `namespace` (all when `None`).
    ///
    /// Edge: the generic read path answers objects of any kind.
    #[expect(
        clippy::disallowed_types,
        reason = "the generic read path answers objects of any kind"
    )]
    fn objects_of(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        let mut out = Vec::new();
        for objects in self.objects.values() {
            if namespace.is_none_or(|n| n == objects.namespace) {
                out.extend(self.builtin_in(resource, objects)?);
            }
        }
        match (resource.group.as_str(), resource.resource.as_str()) {
            ("", "namespaces") if namespace.is_none() => out.extend(all(&self.namespaces)?),
            ("", "nodes") if namespace.is_none() => out.extend(all(&self.nodes)?),
            ("events.k8s.io", "events") => {
                for (ns, events) in &self.events {
                    if namespace.is_none_or(|n| n == ns) {
                        out.extend(all(events)?);
                    }
                }
            }
            _ => {}
        }
        let api_version = resource.api_version();
        out.extend(
            self.dynamic
                .iter()
                .filter(|o| {
                    o.types
                        .as_ref()
                        .is_some_and(|t| t.api_version == api_version && t.kind == resource.kind)
                        && namespace.is_none_or(|n| o.metadata.namespace.as_deref() == Some(n))
                })
                .cloned(),
        );
        Ok(out)
    }

    /// Gives each object a test put here without a `metadata.uid` one, as every object of a
    /// cluster has.
    fn give_uids(&mut self) {
        fn give(kind: &str, meta: &mut ObjectMeta) {
            if meta.uid.is_none() {
                let namespace = meta.namespace.as_deref().unwrap_or_default();
                let name = meta.name.as_deref().unwrap_or_default();
                meta.uid = Some(format!("uid-{kind}-{namespace}-{name}"));
            }
        }
        macro_rules! each {
            ($kind:literal, $items:expr) => {
                for item in &mut $items {
                    give($kind, &mut item.metadata);
                }
            };
        }
        each!("Namespace", self.namespaces);
        each!("Node", self.nodes);
        for object in &mut self.dynamic {
            let kind = object
                .types
                .as_ref()
                .map_or_else(String::new, |t| t.kind.clone());
            give(&kind, &mut object.metadata);
        }
        for objects in self.objects.values_mut() {
            each!("Deployment", objects.deployments);
            each!("StatefulSet", objects.stateful_sets);
            each!("DaemonSet", objects.daemon_sets);
            each!("Job", objects.jobs);
            each!("CronJob", objects.cron_jobs);
            each!("Pod", objects.pods);
            each!("Service", objects.services);
            each!("ConfigMap", objects.config_maps);
            each!("PersistentVolumeClaim", objects.persistent_volume_claims);
            each!("Ingress", objects.ingresses);
            each!(
                "HorizontalPodAutoscaler",
                objects.horizontal_pod_autoscalers
            );
            each!("PodDisruptionBudget", objects.pod_disruption_budgets);
            for summary in &mut objects.secrets {
                give("Secret", &mut summary.secret.metadata);
            }
        }
    }

    /// Deletes the object `current`.
    ///
    /// Edge: the object is of any kind, as stored.
    #[expect(
        clippy::disallowed_types,
        reason = "the object is of any kind, as stored"
    )]
    fn delete(
        &mut self,
        request: &WriteRequest,
        current: Option<Value>,
        preconditions: &Preconditions,
    ) -> Result<(), ClusterError> {
        let target = &request.target;
        let Some(current) = current else {
            return Err(not_found(&format!("{} \"{}\"", target.plural, target.name)));
        };
        check_preconditions(target, &current, preconditions)?;
        let key = format!("{}/{}", target.namespace, target.name);
        if request.dry_run {
            self.dry_runs += 1;
            self.tried.push(request.clone());
            return Ok(());
        }
        if let Some(object) = self.dynamic.iter_mut().find(|o| is_target(o, target))
            && object
                .metadata
                .finalizers
                .as_ref()
                .is_some_and(|items| !items.is_empty())
        {
            let now = k8s_openapi::jiff::Timestamp::from_second(self.now)
                .map_err(|error| ClusterError::Decode(error.to_string()))?;
            object.metadata.deletion_timestamp =
                Some(k8s_openapi::apimachinery::pkg::apis::meta::v1::Time(now));
            self.writes.push(request.clone());
            return Ok(());
        }
        self.remove(target);
        if target.kind == "Secret" {
            self.secret_values.remove(&key);
        }
        self.writes.push(request.clone());
        Ok(())
    }

    /// Whether `group_version` is served: a built-in kind's or one in [`State::served`].
    fn serves(&self, group_version: &str) -> bool {
        builtin_resources()
            .iter()
            .chain(&self.served)
            .any(|r| r.as_ref().api_version() == group_version)
    }

    /// The kind served as `plural` in `api_version`, or empty when none is.
    fn kind_of(&self, api_version: &str, plural: &str) -> String {
        builtin_resources()
            .iter()
            .chain(&self.served)
            .find(|r| r.resource == plural && r.as_ref().api_version() == api_version)
            .map_or_else(String::new, |r| r.kind.clone())
    }

    /// The object `target` names, as JSON: from [`State::dynamic`], or the typed objects of its
    /// namespace (a Secret without its values).
    ///
    /// Edge: the object is of any kind, as stored.
    #[expect(
        clippy::disallowed_types,
        reason = "the object is of any kind, as stored"
    )]
    fn stored(&self, target: &ObjectTarget) -> Result<Option<Value>, ClusterError> {
        if let Some(object) = self.dynamic.iter().find(|o| is_target(o, target)) {
            return json(object).map(Some);
        }
        if target.kind == "Namespace" {
            return find(&self.namespaces, &target.name);
        }
        if target.kind == "Node" {
            return find(&self.nodes, &target.name);
        }
        let Some(objects) = self.objects.get(&target.namespace) else {
            return Ok(None);
        };
        let name = target.name.as_str();
        match target.kind.as_str() {
            "Deployment" => find(&objects.deployments, name),
            "Pod" => find(&objects.pods, name),
            "StatefulSet" => find(&objects.stateful_sets, name),
            "DaemonSet" => find(&objects.daemon_sets, name),
            "Job" => find(&objects.jobs, name),
            "CronJob" => find(&objects.cron_jobs, name),
            "Service" => find(&objects.services, name),
            "ConfigMap" => find(&objects.config_maps, name),
            "PersistentVolumeClaim" => find(&objects.persistent_volume_claims, name),
            "Ingress" => find(&objects.ingresses, name),
            "Secret" => objects
                .secrets
                .iter()
                .find(|s| s.secret.metadata.name.as_deref() == Some(name))
                .map(|s| json(&s.secret))
                .transpose(),
            "HTTPRoute" => objects
                .http_routes
                .iter()
                .find(|r| r.metadata.name.as_deref() == Some(name))
                .map(json)
                .transpose(),
            _ => Ok(None),
        }
    }

    /// Puts `object` where [`State::stored`] finds it, replacing what was there. An object of a
    /// kind held nowhere else goes to [`State::dynamic`].
    ///
    /// Edge: the object is of any kind, as stored.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "the object is of any kind, as stored"
    )]
    fn store(&mut self, target: &ObjectTarget, object: Value) -> Result<(), ClusterError> {
        if let Some(slot) = self.dynamic.iter_mut().find(|o| is_target(o, target)) {
            *slot = decode(object)?;
            return Ok(());
        }
        if target.kind == "Namespace" {
            return put(&mut self.namespaces, &target.name, object);
        }
        if target.kind == "Node" {
            return put(&mut self.nodes, &target.name, object);
        }
        if target.kind == "Secret" {
            keep_values(self, target, &object);
        }
        let namespace = target.namespace.clone();
        let objects = self
            .objects
            .entry(namespace.clone())
            .or_insert_with(|| NamespaceObjects {
                namespace,
                ..NamespaceObjects::default()
            });
        let name = target.name.as_str();
        match target.kind.as_str() {
            "Deployment" => put(&mut objects.deployments, name, object),
            "Pod" => put(&mut objects.pods, name, object),
            "StatefulSet" => put(&mut objects.stateful_sets, name, object),
            "DaemonSet" => put(&mut objects.daemon_sets, name, object),
            "Job" => put(&mut objects.jobs, name, object),
            "CronJob" => put(&mut objects.cron_jobs, name, object),
            "Service" => put(&mut objects.services, name, object),
            "ConfigMap" => put(&mut objects.config_maps, name, object),
            "PersistentVolumeClaim" => put(&mut objects.persistent_volume_claims, name, object),
            "Ingress" => put(&mut objects.ingresses, name, object),
            "Secret" => {
                let key_count = ["data", "stringData"]
                    .iter()
                    .filter_map(|field| object.get(field).and_then(Value::as_object))
                    .map(serde_json::Map::len)
                    .sum();
                let mut secret: Secret = decode(object)?;
                secret.data = None;
                secret.string_data = None;
                match objects
                    .secrets
                    .iter_mut()
                    .find(|s| s.secret.metadata.name.as_deref() == Some(name))
                {
                    Some(summary) => summary.secret = secret,
                    None => objects.secrets.push(SecretSummary { secret, key_count }),
                }
                Ok(())
            }
            "HTTPRoute" => {
                let route = HttpRoute::from_value(object)
                    .map_err(|e| ClusterError::Decode(e.to_string()))?;
                match objects
                    .http_routes
                    .iter_mut()
                    .find(|r| r.metadata.name.as_deref() == Some(name))
                {
                    Some(slot) => *slot = route,
                    None => objects.http_routes.push(route),
                }
                Ok(())
            }
            _ => {
                self.dynamic.push(decode(object)?);
                Ok(())
            }
        }
    }

    /// Takes away the object [`State::stored`] finds for `target`.
    fn remove(&mut self, target: &ObjectTarget) {
        fn named<T: kube::Resource>(items: &mut Vec<T>, name: &str) {
            items.retain(|o| o.meta().name.as_deref() != Some(name));
        }
        self.dynamic.retain(|o| !is_target(o, target));
        // The namespace controller's work, done at once: the objects in it go with it.
        if target.kind == "Namespace" {
            let name = target.name.as_str();
            named(&mut self.namespaces, name);
            self.objects.remove(name);
            self.dynamic
                .retain(|o| o.metadata.namespace.as_deref() != Some(name));
            self.secret_values
                .retain(|key, _| !key.starts_with(&format!("{name}/")));
            return;
        }
        if target.kind == "Node" {
            named(&mut self.nodes, &target.name);
            return;
        }
        let Some(objects) = self.objects.get_mut(&target.namespace) else {
            return;
        };
        let name = target.name.as_str();
        match target.kind.as_str() {
            "Deployment" => named(&mut objects.deployments, name),
            "Pod" => named(&mut objects.pods, name),
            "StatefulSet" => named(&mut objects.stateful_sets, name),
            "DaemonSet" => named(&mut objects.daemon_sets, name),
            "Job" => named(&mut objects.jobs, name),
            "CronJob" => named(&mut objects.cron_jobs, name),
            "Service" => named(&mut objects.services, name),
            "ConfigMap" => named(&mut objects.config_maps, name),
            "PersistentVolumeClaim" => named(&mut objects.persistent_volume_claims, name),
            "Ingress" => named(&mut objects.ingresses, name),
            "Secret" => objects
                .secrets
                .retain(|s| s.secret.metadata.name.as_deref() != Some(name)),
            "HTTPRoute" => objects
                .http_routes
                .retain(|r| r.metadata.name.as_deref() != Some(name)),
            _ => {}
        }
    }
}

impl MemoryCluster {
    /// A cluster holding `state`.
    #[must_use]
    pub fn new(mut state: State) -> Self {
        state.give_uids();
        Self {
            state: Arc::new(Mutex::new(state)),
            changed: tokio::sync::watch::Sender::default(),
        }
    }

    /// Changes the state, for example to take rights away.
    pub fn update(&self, change: impl FnOnce(&mut State)) {
        if let Ok(mut state) = self.state.lock() {
            change(&mut state);
            state.give_uids();
        }
        self.changed.send_replace(());
    }

    /// Reads the state.
    pub fn inspect<T>(&self, read: impl FnOnce(&State) -> T) -> Option<T> {
        self.state.lock().ok().map(|state| read(&state))
    }

    /// `request` under a name made from its body's `metadata.generateName` when it creates an
    /// object with no `metadata.name`, as kube-apiserver makes one. A dry run stores nothing, so
    /// it keeps the prefix as its name.
    ///
    /// Edge: the body is an object of any kind.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "the body is an object of any kind"
    )]
    fn named(&self, request: &WriteRequest) -> Result<Option<WriteRequest>, ClusterError> {
        let WriteBody::Create(body) = &request.body else {
            return Ok(None);
        };
        if request.dry_run {
            return Ok(None);
        }
        let Some(prefix) = body
            .pointer("/metadata/generateName")
            .and_then(Value::as_str)
            .filter(|_| body.pointer("/metadata/name").is_none())
        else {
            return Ok(None);
        };
        let count = {
            let mut state = self.lock()?;
            // The right to create is checked before the name is made.
            let what = format!("{}/{prefix}", request.target.kind);
            if state.forbidden_writes.contains(&what) {
                return Err(forbidden(&what));
            }
            state.generated_names = state.generated_names.saturating_add(1);
            state.generated_names
        };
        let name = format!("{prefix}{count:05}");
        let mut body = body.clone();
        if let Some(metadata) = body.get_mut("metadata").and_then(Value::as_object_mut) {
            metadata.insert("name".to_owned(), Value::String(name.clone()));
        }
        Ok(Some(WriteRequest {
            target: ObjectTarget {
                name,
                ..request.target.clone()
            },
            body: WriteBody::Create(body),
            ..request.clone()
        }))
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, ClusterError> {
        self.state
            .lock()
            .map_err(|e| ClusterError::Transport(format!("in-memory cluster poisoned: {e}")))
    }

    /// The state, unless the cluster-wide read of `resource` is refused.
    fn wide(&self, resource: &str) -> Result<MutexGuard<'_, State>, ClusterError> {
        if self.allowed(None)?.forbidden_resources.contains(resource) {
            return Err(forbidden(resource));
        }
        self.granted(&format!("list {resource}"))?;
        self.lock()
    }

    /// The state, unless reading `resource` in `namespace` (cluster-wide when `None`) is refused.
    fn readable(
        &self,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> Result<MutexGuard<'_, State>, ClusterError> {
        let state = self.allowed(namespace)?;
        let refused = if namespace.is_none() {
            &state.forbidden_resources
        } else {
            &state.forbidden_in_namespaces
        };
        if refused.contains(&resource.key()) {
            return Err(forbidden(&resource.key()));
        }
        Ok(state)
    }

    fn granted(&self, right: &str) -> Result<(), ClusterError> {
        self.lock()?.granted(right)
    }

    /// The objects of `resource`; `None` when the cluster does not serve it.
    #[expect(clippy::disallowed_types, reason = "objects of any kind")]
    async fn stored(
        &self,
        verb: &str,
        resource: &ResourceRef,
        namespace: Option<&str>,
    ) -> Result<Option<Vec<DynamicObject>>, ClusterError> {
        // Not installed comes before any permission, as on a cluster, where discovery tells it
        // from a refusal.
        if !self.lock()?.serves(&resource.api_version()) {
            return Ok(None);
        }
        let hangs = self.lock()?.hanging.contains(&resource.key());
        if hangs {
            std::future::pending::<()>().await;
        }
        self.granted(&format!("{verb} {}", resource.key()))?;
        let items = self
            .readable(resource, namespace)?
            .objects_of(resource, namespace)?;
        Ok(Some(RawList::of(resource, &items)?.objects()?))
    }

    fn allowed(&self, namespace: Option<&str>) -> Result<MutexGuard<'_, State>, ClusterError> {
        let state = self.lock()?;
        if let Some(seconds) = state.busy {
            return Err(ClusterError::Status(
                Status::new(429, "TooManyRequests", "too many requests").with_details(
                    StatusDetails {
                        retry_after_seconds: Some(seconds),
                        ..StatusDetails::default()
                    },
                ),
            ));
        }
        if state.forbid_everything
            || namespace.is_some_and(|n| state.forbidden_namespaces.contains(n))
        {
            return Err(forbidden(namespace.unwrap_or("the cluster")));
        }
        if namespace.is_some_and(|n| state.failing_namespaces.contains(n)) {
            return Err(ClusterError::Status(Status::new(
                500,
                "InternalError",
                "etcdserver: request timed out",
            )));
        }
        Ok(state)
    }
}

impl Cluster for MemoryCluster {
    fn whoami(&self) -> Answer<'_, Identity> {
        Box::pin(async move {
            let state = self.lock()?;
            if state.broken.contains("create selfsubjectreviews") {
                return Err(ClusterError::Status(unavailable()));
            }
            Ok(state.identity.clone())
        })
    }

    fn namespaces(&self) -> Answer<'_, Vec<Namespace>> {
        Box::pin(async move {
            self.granted("list namespaces")?;
            Ok(self.allowed(None)?.namespaces.clone())
        })
    }

    fn namespace_objects<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects> {
        Box::pin(async move { self.allowed(Some(namespace))?.listed(namespace, false) })
    }

    fn namespace_workloads<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects> {
        Box::pin(async move { self.allowed(Some(namespace))?.listed(namespace, true) })
    }

    fn version(&self) -> Answer<'_, String> {
        Box::pin(async move { Ok(self.lock()?.version.clone()) })
    }

    fn kind_schema<'a>(&'a self, kind: &'a GroupVersionKind) -> Answer<'a, Option<KindSchema>> {
        Box::pin(async move {
            let state = self.allowed(None)?;
            if state.forbidden_resources.contains("/openapi/v3") {
                return Err(forbidden("/openapi/v3"));
            }
            let definitions = state.definitions.clone();
            drop(state);
            kind_schemas::kind_schema(&definitions, kind)
                .map_err(|e| ClusterError::Decode(e.to_string()))
        })
    }

    fn readyz(&self) -> Answer<'_, String> {
        Box::pin(async move {
            let state = self.allowed(None)?;
            if state.forbidden_resources.contains("/readyz") {
                return Err(forbidden("/readyz"));
            }
            Ok(if state.readyz.is_empty() {
                "[+]ping ok\n[+]log ok\n[+]etcd ok\nreadyz check passed\n".to_owned()
            } else {
                state.readyz.clone()
            })
        })
    }

    fn kubeconfig_name(&self) -> Option<String> {
        self.lock()
            .ok()
            .map(|s| s.name.clone())
            .filter(|name| !name.is_empty())
    }

    fn pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let key = format!("{namespace}/{pod}");
            let state = self.allowed(Some(namespace))?;
            if state.forbidden_in_namespaces.contains("pods/log") {
                return Err(forbidden("pods/log"));
            }
            let exists = state.objects.get(namespace).is_some_and(|o| {
                o.pods
                    .iter()
                    .any(|p| p.metadata.name.as_deref() == Some(pod))
            });
            if !state.logs.contains_key(&key) && !exists {
                return Err(not_found(&key));
            }
            if !options.previous {
                let own = options
                    .container
                    .as_ref()
                    .and_then(|c| state.logs.get(&format!("{key}/{c}")));
                return Ok(own
                    .or_else(|| state.logs.get(&key))
                    .cloned()
                    .unwrap_or_default());
            }
            state.previous_logs.get(&key).cloned().ok_or_else(|| {
                // The kubelet's refusal, as kube-apiserver passes it on.
                let container = options.container.as_deref().unwrap_or(pod);
                ClusterError::Status(Status::new(
                    400,
                    "BadRequest",
                    format!("previous terminated container {container:?} in pod {pod:?} not found"),
                ))
            })
        })
    }

    fn follow_pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, LogLines> {
        Box::pin(async move {
            let text = self.pod_logs(namespace, pod, options).await?;
            let lines: Vec<Result<String, ClusterError>> =
                text.lines().map(|l| Ok(l.to_owned())).collect();
            let lines: LogLines = Box::pin(futures_util::stream::iter(lines));
            Ok(lines)
        })
    }

    /// An echo shell: it echoes what is typed, as a TTY does, answers each line with the line
    /// (`ls` with a short listing), and exits on `exit [code]` or end of input. Any command but
    /// `/bin/sh` or `sh`, or any command in a container of a pod of [`State::without_shell`] that
    /// is not an ephemeral container, is not found; `sh -c <script that enters /host> sh <node> …`
    /// is a root shell on that node, prompting `root@<node>:~# `.
    fn exec<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        request: &'a ExecRequest,
    ) -> Answer<'a, ExecSession> {
        Box::pin(async move {
            let key = format!("{namespace}/{pod}");
            let has_shell = {
                let state = self.allowed(Some(namespace))?;
                if state.exec_refused.contains(&key) {
                    return Err(forbidden(&format!("pods/exec {key}")));
                }
                let found = state.objects.get(namespace).and_then(|objects| {
                    objects
                        .pods
                        .iter()
                        .find(|p| p.metadata.name.as_deref() == Some(pod))
                });
                let Some(found) = found else {
                    return Err(not_found(&key));
                };
                let ephemeral = found
                    .spec
                    .as_ref()
                    .and_then(|s| s.ephemeral_containers.as_ref())
                    .is_some_and(|list| list.iter().any(|c| c.name == request.container));
                let host = request
                    .command
                    .iter()
                    .any(|arg| arg.contains("chroot /host"))
                    .then(|| request.command.get(4).cloned())
                    .flatten();
                let shell = (ephemeral || !state.without_shell.contains(&key))
                    && matches!(
                        request.command.first().map(String::as_str),
                        Some("/bin/sh" | "sh")
                    );
                drop(state);
                host.map_or_else(
                    || shell.then(|| "$ ".to_owned()),
                    |node| Some(format!("root@{node}:~# ")),
                )
            };
            self.update(|state| state.execs.push(request.command.clone()));
            let (input, shell_input) = tokio::io::duplex(4096);
            let (mut shell_output, output) = tokio::io::duplex(4096);
            let (exited, exit) = tokio::sync::oneshot::channel();
            tokio::spawn(async move {
                let status = match has_shell {
                    Some(prompt) => echo_shell(shell_input, &mut shell_output, &prompt).await,
                    None => ExitStatus::CommandNotFound,
                };
                drop(shell_output);
                let _receiver_gone = exited.send(status);
            });
            let state = Arc::clone(&self.state);
            Ok(ExecSession {
                input: Box::pin(input),
                output: Box::pin(output),
                resize: Box::new(move |size| {
                    if let Ok(mut state) = state.lock() {
                        state.terminal_sizes.push(size);
                    }
                }),
                exit: Box::pin(async move {
                    exit.await.unwrap_or_else(|_closed| {
                        ExitStatus::Failed("the in-memory shell stopped".to_owned())
                    })
                }),
            })
        })
    }

    /// Records the run ([`State::runs`]); refused as `exec` is, and `sh` is the only command found,
    /// but not in a pod of [`State::without_shell`].
    fn run<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
        input: &'a [u8],
    ) -> Answer<'a, ExitStatus> {
        Box::pin(async move {
            let key = format!("{namespace}/{pod}");
            let mut state = self.allowed(Some(namespace))?;
            if state.exec_refused.contains(&key) {
                return Err(forbidden(&format!("pods/exec {key}")));
            }
            let exists = state.objects.get(namespace).is_some_and(|objects| {
                objects
                    .pods
                    .iter()
                    .any(|p| p.metadata.name.as_deref() == Some(pod))
            });
            if !exists {
                return Err(not_found(&key));
            }
            let has_shell = !state.without_shell.contains(&key);
            state.runs.push(Run {
                pod: key,
                container: container.to_owned(),
                command: command.to_vec(),
                input: input.to_vec(),
            });
            drop(state);
            Ok(
                if has_shell
                    && matches!(command.first().map(String::as_str), Some("/bin/sh" | "sh"))
                {
                    ExitStatus::Exited(0)
                } else {
                    ExitStatus::CommandNotFound
                },
            )
        })
    }

    /// Runs one of [`crate::files`]' commands on the pod's [`State::files`] once standard input
    /// has ended. One whose output a test sets, or that is not found, ends without reading it.
    /// Refused as `exec` is, and not found in a container of a pod of
    /// [`State::without_shell`] that is not an ephemeral container.
    fn stream<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
    ) -> Answer<'a, ExecStream> {
        Box::pin(async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let key = format!("{namespace}/{pod}");
            let found = {
                let mut state = self.allowed(Some(namespace))?;
                if state.exec_refused.contains(&key) {
                    return Err(forbidden(&format!("pods/exec {key}")));
                }
                let found = state.objects.get(namespace).and_then(|objects| {
                    objects
                        .pods
                        .iter()
                        .find(|p| p.metadata.name.as_deref() == Some(pod))
                });
                let Some(found) = found else {
                    return Err(not_found(&key));
                };
                let ephemeral = found
                    .spec
                    .as_ref()
                    .and_then(|s| s.ephemeral_containers.as_ref())
                    .is_some_and(|list| list.iter().any(|c| c.name == container));
                let has_tools = ephemeral || !state.without_shell.contains(&key);
                state
                    .streams
                    .push((format!("{key}/{container}"), command.to_vec()));
                drop(state);
                has_tools
            };
            // kube's pipes: unlike a duplex, one whose reader is gone still blocks when it is full.
            let (mut process_input, input) = tokio::io::simplex(64 * 1024);
            let (output, mut process_output) = tokio::io::simplex(64 * 1024);
            let (error, mut process_error) = tokio::io::simplex(64 * 1024);
            let (mut exited, exit) = tokio::sync::oneshot::channel();
            let state = Arc::clone(&self.state);
            let command = command.to_vec();
            tokio::spawn(async move {
                let process = async {
                    let line = format!("{key} {}", command.join(" "));
                    let set = |streams: &BTreeMap<String, Vec<u8>>| {
                        let program = command.first().map(|p| format!("{key} {p}"));
                        let named = program.and_then(|program| streams.get(&program));
                        streams
                            .get(&line)
                            .or(named)
                            .or_else(|| streams.get(&key))
                            .cloned()
                    };
                    let (out, err) = state.lock().map_or((None, None), |s| {
                        (set(&s.stream_output), set(&s.stream_error))
                    });
                    if out.is_some() || err.is_some() {
                        let status = ExitStatus::Exited(i32::from(err.is_some()));
                        let _err = process_error.write_all(&err.unwrap_or_default()).await;
                        let _out = process_output.write_all(&out.unwrap_or_default()).await;
                        status
                    } else if found {
                        let mut stdin = Vec::new();
                        let _read = process_input.read_to_end(&mut stdin).await;
                        // Under one lock, so that commands at the same time see each other's
                        // writes.
                        let ((status, out, err), stalls) = state.lock().map_or_else(
                            |_| ((ExitStatus::Exited(1), Vec::new(), Vec::new()), false),
                            |mut s| {
                                let files = s.files.entry(key).or_default();
                                (files.run(&command, &stdin), files.stalls(&command))
                            },
                        );
                        if stalls {
                            std::future::pending::<()>().await;
                        }
                        let _out = process_output.write_all(&out).await;
                        let _err = process_error.write_all(&err).await;
                        status
                    } else {
                        ExitStatus::CommandNotFound
                    }
                };
                // As with kube, dropping `exit` ends the stream.
                let status = tokio::select! {
                    status = process => Some(status),
                    () = exited.closed() => None,
                };
                let _closed = process_output.shutdown().await;
                let _closed = process_error.shutdown().await;
                if let Some(status) = status {
                    let _receiver_gone = exited.send(status);
                }
            });
            Ok(ExecStream {
                input: Box::pin(crate::adapter::Stdin(input)),
                output: Box::pin(output),
                error: Box::pin(error),
                exit: Box::pin(async move {
                    exit.await.unwrap_or_else(|_closed| {
                        ExitStatus::Failed("the in-memory process stopped".to_owned())
                    })
                }),
            })
        })
    }

    /// Refused with `403 Forbidden` where reads are refused or [`State::refused_rights`] holds
    /// `create pods/portforward`; otherwise connects to the address in [`State::forwards`].
    fn port_forward<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        port: u16,
    ) -> Answer<'a, tokio::io::DuplexStream> {
        Box::pin(async move {
            let key = format!("{namespace}/{pod}:{port}");
            let address = {
                let state = self.allowed(Some(namespace))?;
                if state.refused_rights.contains("create pods/portforward") {
                    return Err(forbidden(&format!("pods/portforward {key}")));
                }
                state.forwards.get(&key).copied()
            };
            let address = address.ok_or_else(|| not_found(&key))?;
            let mut socket = tokio::net::TcpStream::connect(address)
                .await
                .map_err(|e| ClusterError::Transport(e.to_string()))?;
            let (stream, mut carried) = tokio::io::duplex(64 * 1024);
            tokio::spawn(async move {
                let _closed = tokio::io::copy_bidirectional(&mut carried, &mut socket).await;
            });
            Ok(stream)
        })
    }

    fn reveal_versioned_secret<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> Answer<'a, crate::port::RevealedSecret> {
        Box::pin(async move {
            let key = format!("{namespace}/{name}");
            let mut state = self.allowed(Some(namespace))?;
            if state.forbidden_in_namespaces.contains("secrets") {
                return Err(forbidden(&key));
            }
            state.secret_reads += 1;
            let values = state
                .secret_values
                .get(&key)
                .cloned()
                .ok_or_else(|| not_found(&key))?;
            let resource_version = state
                .objects
                .get(namespace)
                .and_then(|objects| {
                    objects
                        .secrets
                        .iter()
                        .find(|s| s.secret.metadata.name.as_deref() == Some(name))
                })
                .and_then(|s| s.secret.metadata.resource_version.clone());
            drop(state);
            Ok(crate::port::RevealedSecret {
                resource_version,
                values,
            })
        })
    }

    fn cluster_pods(&self, limit: usize) -> Answer<'_, ClusterPods> {
        Box::pin(async move {
            let all: Vec<_> = self
                .wide("pods")?
                .objects
                .values()
                .flat_map(|o| o.pods.clone())
                .collect();
            let mut pods = Vec::new();
            for pod in &all {
                let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
                if matches!(phase, Some("Succeeded" | "Failed")) {
                    continue;
                }
                pods.push(crate::ClusterPod::of(pod)?);
            }
            let truncated = pods.len() > limit;
            pods.truncate(limit);
            Ok(ClusterPods { pods, truncated })
        })
    }

    fn node_pods<'a>(&'a self, node: &'a str) -> Answer<'a, Vec<Pod>> {
        Box::pin(async move {
            Ok(self
                .wide("pods")?
                .objects
                .values()
                .flat_map(|o| o.pods.iter())
                .filter(|pod| {
                    let spec_node = pod.spec.as_ref().and_then(|s| s.node_name.as_deref());
                    let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
                    spec_node == Some(node) && !matches!(phase, Some("Succeeded" | "Failed"))
                })
                .cloned()
                .collect())
        })
    }

    fn cluster_workloads<'a>(
        &'a self,
        resource: &'a ResourceRef,
        limit: usize,
    ) -> Answer<'a, Option<ClusterWorkloads>> {
        Box::pin(async move {
            let Some(objects) = self.stored("list", resource, None).await? else {
                return Ok(None);
            };
            let truncated = objects.len() > limit;
            let workloads = objects
                .into_iter()
                .take(limit)
                .map(|o| crate::wide::cluster_workload(resource, o.metadata, &o.data))
                .collect();
            Ok(Some(ClusterWorkloads {
                workloads,
                truncated,
            }))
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
            // StorageClasses are served without being among the built-in kinds.
            let class = resource.group == "storage.k8s.io";
            if !class && !self.lock()?.serves(&resource.api_version()) {
                return Ok(None);
            }
            let objects = self.list_raw(resource, namespace).await?.objects()?;
            for object in objects.iter().take(limit) {
                let object = serde_json::value::to_raw_value(object)
                    .map_err(|e| ClusterError::Decode(e.to_string()))?;
                each(&object)?;
            }
            Ok(Some(objects.len() > limit))
        })
    }

    fn cluster_events(&self, limit: usize) -> Answer<'_, ClusterEvents> {
        Box::pin(async move {
            let mut events: Vec<Event> = self
                .wide("events.events.k8s.io")?
                .events
                .values()
                .flatten()
                .cloned()
                .collect();
            let truncated = events.len() > limit;
            events.truncate(limit);
            Ok(ClusterEvents { events, truncated })
        })
    }

    fn serves<'a>(&'a self, group_version: &'a str) -> Answer<'a, Option<bool>> {
        Box::pin(async move { Ok(Some(self.lock()?.serves(group_version))) })
    }

    fn served_resources(&self) -> Answer<'_, Vec<ServedResource>> {
        Box::pin(async move {
            let state = self.lock()?;
            if let Some(error) = state.discovery_error.clone() {
                return Err(error);
            }
            let mut served = builtin_resources();
            served.extend(state.served.iter().cloned());
            drop(state);
            served.sort();
            Ok(served)
        })
    }

    /// Edge: any kind the cluster serves.
    #[expect(clippy::disallowed_types, reason = "any kind the cluster serves")]
    fn list_objects<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Vec<DynamicObject>>> {
        Box::pin(self.stored("list", resource, namespace))
    }

    fn list_table<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Table>> {
        Box::pin(async move {
            let Some(items) = self.list_objects(resource, namespace).await? else {
                return Ok(None);
            };
            let state = self.lock()?;
            let columns = state
                .printer_columns
                .get(&resource.key())
                .map_or(&[][..], Vec::as_slice);
            Ok(Some(render_table(&items, columns, state.now)))
        })
    }

    fn list_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Vec<ObjectMeta>>> {
        Box::pin(async move {
            Ok(self.list_objects(resource, namespace).await?.map(|items| {
                items
                    .into_iter()
                    .map(|o| {
                        let mut metadata = o.metadata;
                        hide_metadata(resource, &mut metadata);
                        metadata
                    })
                    .collect()
            }))
        })
    }

    fn list_served_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: &'a str,
    ) -> Answer<'a, Option<Vec<ObjectMeta>>> {
        Box::pin(async move { self.list_metadata(resource, Some(namespace)).await })
    }

    fn access_rules<'a>(&'a self, namespace: &'a str) -> Answer<'a, AccessRules> {
        Box::pin(async move {
            // The review itself is open to everyone; what it says follows this cluster's refusals.
            // A Namespace whose writes are refused leaves the person reading everything in it.
            let (refused, read_only) = {
                let state = self.lock()?;
                if let Some(rules) = state.access_rules.get(namespace) {
                    return rules.clone().ok_or_else(|| {
                        ClusterError::Status(Status::new(500, "InternalError", "the review failed"))
                    });
                }
                (
                    state.forbid_everything || state.forbidden_namespaces.contains(namespace),
                    state
                        .forbidden_writes
                        .contains(&format!("Namespace/{namespace}")),
                )
            };
            Ok(if refused {
                AccessRules::default()
            } else if read_only {
                AccessRules {
                    rules: vec![AccessRule {
                        verbs: vec!["get".to_owned(), "list".to_owned(), "watch".to_owned()],
                        groups: vec!["*".to_owned()],
                    }],
                    incomplete: false,
                }
            } else {
                AccessRules::everything()
            })
        })
    }

    fn list_raw<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, RawList> {
        Box::pin(async move {
            self.granted(&format!("list {}", resource.key()))?;
            let state = self.readable(resource, namespace)?;
            let items = match (resource.group.as_str(), resource.resource.as_str()) {
                ("apps", "replicasets") => in_namespace(&state.replica_sets, namespace)?,
                ("apps", "controllerrevisions") => {
                    in_namespace(&state.controller_revisions, namespace)?
                }
                ("", "resourcequotas") => in_namespace(&state.resource_quotas, namespace)?,
                ("storage.k8s.io", "storageclasses") => match &state.storage_classes {
                    Some(classes) => all(classes)?,
                    None => return Err(forbidden(&resource.key())),
                },
                _ => state.objects_of(resource, namespace)?,
            };
            drop(state);
            RawList::of(resource, &items)
        })
    }

    fn list_raw_labelled<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        key: &'a str,
        value: &'a str,
    ) -> Answer<'a, RawList> {
        Box::pin(async move {
            let mut items = self.list_raw(resource, namespace).await?.objects()?;
            items.retain(|o| {
                o.metadata
                    .labels
                    .as_ref()
                    .and_then(|l| l.get(key))
                    .is_some_and(|v| v == value)
            });
            RawList::of(resource, &items)
        })
    }

    fn list_labelled<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        key: &'a str,
        value: &'a str,
    ) -> Answer<'a, Vec<ObjectMeta>> {
        Box::pin(async move {
            Ok(self
                .list_raw_labelled(resource, namespace, key, value)
                .await?
                .objects()?
                .into_iter()
                .map(|o| {
                    let mut metadata = o.metadata;
                    hide_metadata(resource, &mut metadata);
                    metadata
                })
                .collect())
        })
    }

    fn list_events<'a>(&'a self, namespace: &'a str, fields: &'a str) -> Answer<'a, Vec<Event>> {
        Box::pin(async move {
            let mut events = crate::ClusterExt::list::<Event>(self, Some(namespace)).await?;
            events.retain(|event| {
                fields.split(',').all(|field| {
                    let Some((key, value)) = field.split_once('=') else {
                        return false;
                    };
                    (match key {
                        "regarding.kind" => {
                            event.regarding.as_ref().and_then(|r| r.kind.as_deref())
                        }
                        "reason" => event.reason.as_deref(),
                        "type" => event.type_.as_deref(),
                        _ => None,
                    }) == Some(value)
                })
            });
            Ok(events)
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
        Box::pin(async move {
            let mut resource = resource.clone();
            if resource.kind.is_empty() {
                resource.kind = self
                    .lock()?
                    .kind_of(&resource.api_version(), &resource.resource);
            }
            let resource = &resource;
            self.lock()?.object_reads += 1;
            let Some(items) = self.stored("get", resource, namespace).await? else {
                return Ok(None);
            };
            let found = items
                .into_iter()
                .find(|o| o.metadata.name.as_deref() == Some(name))
                .ok_or_else(|| not_found(&format!("{} {name}", resource.key())))?;
            let what = format!("{}/{name}", resource.kind);
            self.lock()?.write_status(&what, resource, name);
            Ok(Some(found))
        })
    }

    fn watch_object<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
        timeout: std::time::Duration,
    ) -> ObjectStates<'a> {
        use futures_util::StreamExt as _;
        let states = futures_util::stream::try_unfold(
            (self.changed.subscribe(), true),
            move |(mut changed, first)| async move {
                let verb = if first { "list" } else { "watch" };
                if !first {
                    self.granted(&format!("watch {}", resource.key()))?;
                    if changed.changed().await.is_err() {
                        return Ok(None);
                    }
                }
                let items = self.stored(verb, resource, namespace).await?;
                let object = items
                    .into_iter()
                    .flatten()
                    .find(|o| o.metadata.name.as_deref() == Some(name));
                Ok(Some((object, (changed, false))))
            },
        );
        Box::pin(states.take_until(tokio::time::sleep(timeout)))
    }

    // ── Writes ───────────────────────────────────────────────────────────────────────────────

    /// Writes as kube-apiserver does, as far as Zeabur's writes reach (checked against k3s by the
    /// write contract, `tests/contract/`): `409 AlreadyExists` for a taken name, all-or-nothing
    /// JSON Patch (`422 Invalid` for a failed operation, `404 NotFound` for a missing object),
    /// strict field validation [k8s-validation], `409 Conflict` for a deletion whose preconditions
    /// fail, and on each stored write the next `resourceVersion` and `generation` [k8s-generation],
    /// recorded in [`State::writes`]. A Secret's values are held apart ([`State::secret_values`]),
    /// so a patch of one is only recorded.
    ///
    /// [k8s-validation]: https://kubernetes.io/docs/reference/using-api/api-concepts/#field-validation
    /// [k8s-generation]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md#metadata
    ///
    /// Edge: the written object is of any kind, as stored.
    #[expect(clippy::too_many_lines, reason = "the steps of one write, in order")]
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "the written object is of any kind, as stored"
    )]
    fn write<'a>(&'a self, request: &'a WriteRequest) -> Answer<'a, Written> {
        Box::pin(async move {
            if let Some(named) = self.named(request)? {
                return self.write(&named).await;
            }
            let target = &request.target;
            // kube-apiserver authorises a request for `namespaces/{name}` in namespace `name`
            // (`RequestInfoFactory`, k8s.io/apiserver/pkg/endpoints/request/requestinfo.go).
            let namespace = if target.kind == "Namespace" {
                &target.name
            } else {
                &target.namespace
            };
            let mut state = self.allowed(Some(namespace))?;
            if state.cluster_wide_denied && creates_namespace(request) {
                return Err(forbidden("namespaces"));
            }
            let what = format!("{}/{}", target.kind, target.name);
            let patches = !matches!(
                request.body,
                WriteBody::Create(_) | WriteBody::CreateAs { .. } | WriteBody::Delete(_)
            );
            if state.forbidden_writes.contains(&what)
                || (patches && state.forbidden_writes.contains(&format!("patch {what}")))
            {
                return Err(forbidden(&what));
            }
            if let Some(refusal) = state.target_admission_refusals.get(target) {
                return Err(ClusterError::Status(refusal.clone()));
            }
            if let Some(refusal) = state.refusal(&what, request.dry_run) {
                return Err(ClusterError::Status(refusal));
            }
            if matches!(
                request.body,
                WriteBody::Create(_) | WriteBody::CreateAs { .. }
            ) && let Some(refusal) = state.create_refusals.get(&target.kind)
            {
                return Err(ClusterError::Status(refusal.clone()));
            }
            let warnings = state.write_warnings.get(&what).cloned().unwrap_or_default();
            if !request.dry_run
                && let Some(other) = state.before_writes.remove(&what)
            {
                state.store(target, other)?;
            }
            let current = state.stored(target)?;
            // The NamespaceLifecycle admission plugin refuses a new object, dry run or not, in a
            // namespace that does not exist (k8s.io/apiserver/pkg/admission/plugin/namespace/
            // lifecycle/admission.go, `Admit`).
            if state.namespace_lifecycle
                && current.is_none()
                && !target.namespace.is_empty()
                && target.kind != "Namespace"
                && matches!(
                    request.body,
                    WriteBody::Create(_)
                        | WriteBody::CreateAs { .. }
                        | WriteBody::Apply(_)
                        | WriteBody::ApplyAs { .. }
                )
                && !state
                    .namespaces
                    .iter()
                    .any(|n| n.metadata.name.as_ref() == Some(&target.namespace))
            {
                return Err(not_found(&format!("namespaces \"{}\"", target.namespace)));
            }
            let version = current
                .as_ref()
                .and_then(|o| o.pointer("/metadata/resourceVersion"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            if let WriteBody::Delete(preconditions) = &request.body {
                state.delete(request, current, preconditions)?;
                drop(state);
                self.changed.send_replace(());
                return Ok(Written {
                    resource_version: version,
                    warnings,
                    ..Written::default()
                });
            }
            // A Secret's values are held apart; a patch sees them as kube-apiserver keeps them.
            let current = match current {
                Some(mut secret) if target.kind == "Secret" => {
                    let data: BTreeMap<String, k8s_openapi::ByteString> = state
                        .secret_values
                        .get(&format!("{}/{}", target.namespace, target.name))
                        .into_iter()
                        .flatten()
                        .map(|(k, v)| (k.clone(), k8s_openapi::ByteString(v.clone())))
                        .collect();
                    let data = serde_json::to_value(data)
                        .map_err(|e| ClusterError::Decode(e.to_string()))?;
                    if let Some(fields) = secret.as_object_mut() {
                        fields.insert("data".to_owned(), data);
                    }
                    Some(secret)
                }
                current => current,
            };
            // A patch or an apply that names a `resourceVersion` requires the object to be at it.
            if let (
                WriteBody::MergePatch(body)
                | WriteBody::Apply(body)
                | WriteBody::ApplyAs { object: body, .. },
                Some(_),
            ) = (&request.body, &current)
                && let Some(wanted) = body
                    .pointer("/metadata/resourceVersion")
                    .and_then(Value::as_str)
                && Some(wanted) != version.as_deref()
            {
                return Err(modified(target));
            }
            if let WriteBody::MergePatch(body)
            | WriteBody::Apply(body)
            | WriteBody::ApplyAs { object: body, .. } = &request.body
            {
                check_uid(target, body, current.as_ref())?;
            }
            let mut object = match (&request.body, &current) {
                (WriteBody::Delete(_), _) => return Err(not_applied()),
                (WriteBody::CreateAs { .. }, Some(_)) => return Err(modified(target)),
                (WriteBody::Create(_), Some(_)) => {
                    return Err(ClusterError::Status(Status::new(
                        409,
                        "AlreadyExists",
                        format!("{} \"{}\" already exists", target.plural, target.name),
                    )));
                }
                (
                    WriteBody::Create(body)
                    | WriteBody::CreateAs { object: body, .. }
                    | WriteBody::Apply(body)
                    | WriteBody::ApplyAs { object: body, .. },
                    None,
                ) => created(target, body)?,
                (WriteBody::EphemeralContainers(_), _)
                    if state.without_ephemeral_containers || target.kind != "Pod" =>
                {
                    return Err(not_found(
                        "the server could not find the requested resource",
                    ));
                }
                (
                    WriteBody::JsonPatch(_)
                    | WriteBody::MergePatch(_)
                    | WriteBody::EphemeralContainers(_),
                    None,
                ) => {
                    return Err(not_found(&format!("{} \"{}\"", target.plural, target.name)));
                }
                (WriteBody::JsonPatch(operations), Some(current)) => {
                    patched(target, current, operations)?
                }
                (WriteBody::MergePatch(body), Some(current)) => {
                    let mut object = current.clone();
                    json_patch::merge(&mut object, body);
                    object
                }
                (WriteBody::Apply(body), Some(current)) => {
                    applied(current, body, crate::port::FIELD_MANAGER, false)?
                }
                (
                    WriteBody::ApplyAs {
                        field_manager,
                        object,
                        force,
                    },
                    Some(current),
                ) => applied(current, object, field_manager, *force)?,
                (WriteBody::EphemeralContainers(operations), Some(current)) => {
                    with_ephemeral_containers(current, operations)?
                }
            };
            if target.kind == "Secret" {
                object = folded(object)?;
                if let Some(old) = &current
                    && old.get("immutable").and_then(Value::as_bool) == Some(true)
                    && (old.get("data") != object.get("data")
                        || old.get("immutable") != object.get("immutable"))
                {
                    return Err(invalid("Secret is immutable"));
                }
            }
            if let WriteBody::JsonPatch(_) | WriteBody::MergePatch(_) = &request.body {
                record_patch(&mut object, crate::port::FIELD_MANAGER, state.now);
            }
            if let WriteBody::Apply(body) = &request.body {
                own(
                    &mut object,
                    crate::port::FIELD_MANAGER,
                    "Apply",
                    body,
                    state.now,
                );
            }
            if let WriteBody::ApplyAs {
                field_manager,
                object: body,
                ..
            }
            | WriteBody::CreateAs {
                field_manager,
                object: body,
            } = &request.body
            {
                own(&mut object, field_manager, "Apply", body, state.now);
            }
            if request.dry_run {
                state.dry_runs += 1;
                state.tried.push(request.clone());
                drop(state);
                return Ok(Written {
                    resource_version: version,
                    object: Some(answered(target, object)?),
                    warnings,
                    ..Written::default()
                });
            }
            let next = version
                .as_deref()
                .and_then(|v| v.parse::<u64>().ok())
                .map_or_else(|| "1".to_owned(), |v| v.saturating_add(1).to_string());
            if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
                metadata.insert("resourceVersion".to_owned(), Value::String(next.clone()));
                if !metadata.contains_key("uid") {
                    state.uids = state.uids.saturating_add(1);
                    metadata.insert(
                        "uid".to_owned(),
                        Value::String(format!("uid-{}", state.uids)),
                    );
                }
            }
            let generation = object
                .pointer("/metadata/generation")
                .and_then(Value::as_i64);
            let uid = object
                .pointer("/metadata/uid")
                .and_then(Value::as_str)
                .map(str::to_owned);
            state.store(target, object.clone())?;
            state.writes.push(request.clone());
            drop(state);
            self.changed.send_replace(());
            Ok(Written {
                resource_version: Some(next),
                generation,
                uid,
                object: Some(answered(target, object)?),
                warnings,
            })
        })
    }

    /// Issues a token as kube-apiserver does: refused with `403` when `create
    /// serviceaccounts/token` is among [`State::refused_rights`], `404` when the ServiceAccount
    /// is not held, `422` under ten minutes; its expiry counts from [`State::now`], cut to
    /// [`State::max_token_seconds`].
    fn request_token<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
        seconds: i64,
    ) -> Answer<'a, IssuedToken> {
        Box::pin(async move {
            let mut state = self.allowed(Some(namespace))?;
            if state
                .refused_rights
                .contains("create serviceaccounts/token")
            {
                return Err(forbidden("serviceaccounts/token"));
            }
            let target = ObjectTarget {
                api_version: "v1".to_owned(),
                kind: "ServiceAccount".to_owned(),
                plural: "serviceaccounts".to_owned(),
                namespace: namespace.to_owned(),
                name: name.to_owned(),
            };
            if state.stored(&target)?.is_none() {
                return Err(not_found(&format!("serviceaccounts \"{name}\"")));
            }
            if seconds < 600 {
                return Err(ClusterError::Status(Status::new(
                    422,
                    "Invalid",
                    "spec.expirationSeconds: may not specify a duration less than 10 minutes",
                )));
            }
            let lasts = state
                .max_token_seconds
                .map_or(seconds, |max| seconds.min(max));
            let expires_at =
                k8s_openapi::jiff::Timestamp::from_second(state.now.saturating_add(lasts))
                    .map_err(|e| ClusterError::Decode(e.to_string()))?;
            state
                .issued_tokens
                .push((format!("{namespace}/{name}"), seconds));
            let token = format!("memory-token-{}", state.issued_tokens.len());
            drop(state);
            Ok(IssuedToken { token, expires_at })
        })
    }

    // ── Reads for releases, storage and YAML edits ───────────────────────────────────────────

    /// Allowed unless every call is refused, the namespace is, the request is cluster-wide and
    /// [`State::cluster_wide_denied`], it is among [`State::refused_rights`], or it names an
    /// object whose writes are refused ([`State::forbidden_writes`]); admission refusals are
    /// allowed, as on a cluster.
    fn review_access<'a>(&'a self, request: &'a Denied) -> Answer<'a, bool> {
        if let Some(review) = self.inspect(|state| state.review).flatten() {
            return review(request);
        }
        Box::pin(async move {
            let state = self.lock()?;
            let namespace = request.namespace.as_deref();
            if state.failed_reviews.contains(namespace.unwrap_or_default()) {
                return Err(ClusterError::Transport("access check failed".to_owned()));
            }
            let refused_object = request.name.as_ref().is_some_and(|name| {
                state.forbidden_writes.iter().any(|key| {
                    key.rsplit_once('/')
                        .is_some_and(|(_, refused)| refused == name)
                })
            });
            let refused_right = state
                .refused_rights
                .contains(&format!("{} {}", request.verb, request.resource));
            Ok(!(state.forbid_everything
                || refused_right
                || (namespace.is_none() && state.cluster_wide_denied)
                || namespace.is_some_and(|n| state.forbidden_namespaces.contains(n))
                || refused_object))
        })
    }

    /// Answered from the RBAC objects among [`State::dynamic`]; refused when
    /// [`State::refused_rights`] has `create subjectaccessreviews`.
    fn review_access_of<'a>(&'a self, who: &'a Identity, request: &'a Denied) -> Answer<'a, bool> {
        Box::pin(async move {
            let state = self.lock()?;
            if state.forbid_everything
                || state.refused_rights.contains("create subjectaccessreviews")
            {
                return Err(forbidden("subjectaccessreviews"));
            }
            Ok(rbac::allows(&state.dynamic, who, request))
        })
    }

    /// The Service's [`ProxyAnswer`]; `404` as kube-apiserver gives for a Service that does not
    /// exist.
    fn proxy_get<'a>(
        &'a self,
        service: &'a ServicePort,
        path_and_query: &'a str,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut state = self.allowed(Some(&service.namespace))?;
            state
                .proxy_requests
                .push(format!("{service}{path_and_query}"));
            let key = service.to_string();
            let text = state.proxied_text.get(&key).copied();
            let json = state.proxied.get(&key).copied();
            drop(state);
            match (text, json) {
                (Some(answer), _) => answer(path_and_query).map_err(ClusterError::Status),
                (None, Some(answer)) => answer(path_and_query)
                    .map(|value| value.to_string())
                    .map_err(ClusterError::Status),
                (None, None) => Err(not_found(&format!("services \"{}\"", service.name))),
            }
        })
    }
}

/// The kinds kube-apiserver keeps a `metadata.generation` for, of those Zeabur writes: the
/// workloads and Ingresses, not ConfigMaps, Services or PersistentVolumeClaims.
const GENERATION_KINDS: [&str; 6] = [
    "Deployment",
    "StatefulSet",
    "DaemonSet",
    "Job",
    "CronJob",
    "Ingress",
];

/// What `ls` prints in the echo shell, a few entries of an application's folder.
const LISTING: &str = "dist  node_modules  package.json  public  server.js";

/// The shell of [`MemoryCluster`]'s `exec`, until `exit` or the end of `input`. Write errors
/// end it as end of input does: nobody is reading any more.
async fn echo_shell(
    mut input: impl tokio::io::AsyncRead + Unpin,
    output: &mut (impl tokio::io::AsyncWrite + Unpin),
    prompt: &str,
) -> ExitStatus {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let mut line = Vec::new();
    let mut buffer = [0_u8; 1024];
    if output.write_all(prompt.as_bytes()).await.is_err() {
        return ExitStatus::Exited(0);
    }
    loop {
        let read = match input.read(&mut buffer).await {
            Ok(0) | Err(_) => return ExitStatus::Exited(0),
            Ok(read) => read,
        };
        let mut echo = Vec::new();
        for &byte in buffer.iter().take(read) {
            if byte != b'\r' && byte != b'\n' {
                line.push(byte);
                echo.push(byte);
                continue;
            }
            let text = String::from_utf8_lossy(&line).trim().to_owned();
            line.clear();
            if let Some(code) = text.strip_prefix("exit") {
                let _closing = output.write_all(&echo).await;
                let _closing = output.write_all(b"\r\n").await;
                return ExitStatus::Exited(code.trim().parse().unwrap_or(0));
            }
            if text.is_empty() {
                echo.extend_from_slice(format!("\r\n{prompt}").as_bytes());
            } else if text == "ls" {
                echo.extend_from_slice(format!("\r\n{LISTING}\r\n{prompt}").as_bytes());
            } else {
                echo.extend_from_slice(format!("\r\n{text}\r\n{prompt}").as_bytes());
            }
        }
        if output.write_all(&echo).await.is_err() {
            return ExitStatus::Exited(0);
        }
    }
}

/// Whether the dynamic object `object` is the one `target` names.
///
/// Edge: the object is of any kind.
#[expect(clippy::disallowed_types, reason = "the object is of any kind")]
fn is_target(object: &DynamicObject, target: &ObjectTarget) -> bool {
    object
        .types
        .as_ref()
        .is_some_and(|t| t.api_version == target.api_version && t.kind == target.kind)
        && object.metadata.namespace.as_deref().unwrap_or_default() == target.namespace
        && object.metadata.name.as_deref() == Some(target.name.as_str())
}

/// Edge: objects are stored as the JSON of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "objects are stored as the JSON of any kind"
)]
fn json<T: Serialize>(object: &T) -> Result<Value, ClusterError> {
    serde_json::to_value(object).map_err(|e| ClusterError::Decode(e.to_string()))
}

/// Edge: objects are stored as the JSON of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "objects are stored as the JSON of any kind"
)]
fn decode<T: DeserializeOwned>(object: Value) -> Result<T, ClusterError> {
    serde_json::from_value(object).map_err(|e| ClusterError::Decode(e.to_string()))
}

/// The object called `name` in `items`, as JSON.
///
/// Edge: objects are stored as the JSON of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "objects are stored as the JSON of any kind"
)]
fn find<T>(items: &[T], name: &str) -> Result<Option<Value>, ClusterError>
where
    T: kube::Resource + Serialize,
{
    items
        .iter()
        .find(|o| o.meta().name.as_deref() == Some(name))
        .map(json)
        .transpose()
}

/// Puts `object` in `items` in place of the object called `name`, or after the others.
/// A `POST` of a Namespace, which kube-apiserver authorises cluster-wide.
fn creates_namespace(request: &WriteRequest) -> bool {
    request.target.kind == "Namespace" && matches!(request.body, WriteBody::Create(_))
}

/// Edge: objects are stored as the JSON of any kind.
#[expect(
    clippy::disallowed_types,
    reason = "objects are stored as the JSON of any kind"
)]
fn put<T>(items: &mut Vec<T>, name: &str, object: Value) -> Result<(), ClusterError>
where
    T: kube::Resource + DeserializeOwned,
{
    let object: T = decode(object)?;
    match items
        .iter_mut()
        .find(|o| o.meta().name.as_deref() == Some(name))
    {
        Some(slot) => *slot = object,
        None => items.push(object),
    }
    Ok(())
}

/// A new object as kube-apiserver stores it: in the target's namespace, with generation 1 for
/// the kinds that keep one; refused (`400`) when its kind's schema does not know a field.
///
/// Edge: the body is an object of any kind.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the body is an object of any kind"
)]
fn created(target: &ObjectTarget, body: &Value) -> Result<Value, ClusterError> {
    if let Some(field) = unknown_field(&target.kind, body) {
        return Err(ClusterError::Status(Status::new(
            400,
            "BadRequest",
            format!(
                "{} in version \"{}\" cannot be handled as a {}: {field}",
                target.kind, target.api_version, target.kind
            ),
        )));
    }
    let mut object = body.clone();
    if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
        metadata.insert(
            "namespace".to_owned(),
            Value::String(target.namespace.clone()),
        );
        if GENERATION_KINDS.contains(&target.kind.as_str()) {
            metadata.insert("generation".to_owned(), Value::from(1));
        }
    }
    Ok(object)
}

/// `object` as a write answers it: a Secret without its values, as [`crate::write`] decodes one.
///
/// Edge: the object is of any kind.
#[expect(clippy::disallowed_types, reason = "the object is of any kind")]
fn answered(target: &ObjectTarget, object: Value) -> Result<Value, ClusterError> {
    if target.kind != "Secret" {
        return Ok(object);
    }
    let decode = |e: serde_json::Error| ClusterError::Decode(e.to_string());
    let bytes = serde_json::to_vec(&object).map_err(decode)?;
    serde_json::to_value(crate::secrets::one(&bytes)?).map_err(decode)
}

/// `secret` with its `stringData` merged into `data`, as kube-apiserver stores and answers a
/// Secret [k8s-secret]: a key in both takes the `stringData` value.
///
/// [k8s-secret]: https://kubernetes.io/docs/reference/kubernetes-api/config-and-storage-resources/secret-v1/
///
/// Edge: the Secret arrives as written, of any shape.
#[expect(
    clippy::disallowed_types,
    reason = "the Secret arrives as written, of any shape"
)]
fn folded(secret: Value) -> Result<Value, ClusterError> {
    let decode = |e: serde_json::Error| ClusterError::Decode(e.to_string());
    let mut typed: Secret = serde_json::from_value(secret).map_err(decode)?;
    if let Some(string_data) = typed.string_data.take() {
        typed.data.get_or_insert_default().extend(
            string_data
                .into_iter()
                .map(|(k, v)| (k, k8s_openapi::ByteString(v.into_bytes()))),
        );
    }
    serde_json::to_value(typed).map_err(decode)
}

/// A written Secret's `data`, kept as its values for [`Cluster::reveal_secret`].
///
/// Edge: the object is of any kind; only a Secret is read.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the object is of any kind; only a Secret is read"
)]
fn keep_values(state: &mut State, target: &ObjectTarget, object: &Value) {
    let values: BTreeMap<String, Vec<u8>> = object
        .get("data")
        .cloned()
        .and_then(|d| serde_json::from_value::<BTreeMap<String, k8s_openapi::ByteString>>(d).ok())
        .into_iter()
        .flatten()
        .map(|(k, v)| (k, v.0))
        .collect();
    let key = format!("{}/{}", target.namespace, target.name);
    state.secret_values.insert(key, values);
}

/// The refusal of a write that names another `resourceVersion` than the object has.
fn modified(target: &ObjectTarget) -> ClusterError {
    ClusterError::Status(Status::new(
        409,
        "Conflict",
        format!(
            "Operation cannot be fulfilled on {} \"{}\": the object has been modified; please \
             apply your changes to the latest version and try again",
            target.plural, target.name
        ),
    ))
}

/// Refuses a `body` that names another uid than `current` has, as kube-apiserver does: `422` as
/// the uid is immutable, and `409` when there is no object [k8s-validate-meta] [k8s-apply-uid].
///
/// [k8s-validate-meta]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apimachinery/pkg/api/validation/objectmeta.go#L254
/// [k8s-apply-uid]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go#L601-L607
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the object is of any kind"
)]
fn check_uid(
    target: &ObjectTarget,
    body: &Value,
    current: Option<&Value>,
) -> Result<(), ClusterError> {
    let uid = |object: &Value| {
        object
            .pointer("/metadata/uid")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let Some(wanted) = uid(body) else {
        return Ok(());
    };
    match current {
        None => Err(ClusterError::Status(Status::new(
            409,
            "Conflict",
            format!(
                "Operation cannot be fulfilled on {} \"{}\": uid mismatch: the provided object \
                 specified uid {wanted}, and no existing object was found",
                target.plural, target.name
            ),
        ))),
        Some(current) if uid(current).as_ref() != Some(&wanted) => Err(invalid("metadata.uid")),
        Some(_) => Ok(()),
    }
}

/// `current` after the JSON Patch `operations`, with the next generation when its `spec`
/// changed; `422` when an operation fails or the result has a field its kind does not know.
///
/// Edge: the object is of any kind, and the patch a JSON Patch.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the object is of any kind, and the patch a JSON Patch"
)]
fn patched(
    target: &ObjectTarget,
    current: &Value,
    operations: &Value,
) -> Result<Value, ClusterError> {
    let operations = operations.as_array().map_or(&[][..], Vec::as_slice);
    let mut object = apply_patch(current, operations)?;
    if let Some(field) = unknown_field(&target.kind, &object) {
        return Err(invalid(&field));
    }
    if object.get("spec") != current.get("spec")
        && let Some(generation) = object.pointer_mut("/metadata/generation")
        && let Some(value) = generation.as_i64()
    {
        *generation = Value::from(value.saturating_add(1));
    }
    Ok(object)
}

/// A field of an object that a field manager owns: the manager, and the field's keys from the
/// object's root.
type OwnedField = (String, Vec<String>);

/// Applies the map fields tracked in `managedFields` [k8s-ssa-conflicts]. Lists are atomic.
///
/// [k8s-ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "fieldsV1 is a trie of field paths with no schema, over an object of any kind"
)]
fn applied(
    current: &Value,
    body: &Value,
    manager: &str,
    force: bool,
) -> Result<Value, ClusterError> {
    fn leaves(fields: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        let Some(fields) = fields.as_object() else {
            return;
        };
        let children: Vec<_> = fields
            .iter()
            .filter_map(|(key, child)| Some((key.strip_prefix("f:")?, child)))
            .collect();
        if !path.is_empty() && children.is_empty() && fields.keys().all(|k| k == ".") {
            out.push(path.clone());
        }
        for (key, child) in children {
            path.push(key.to_owned());
            leaves(child, path, out);
            path.pop();
        }
    }
    fn at<'a>(object: &'a Value, path: &[String]) -> Option<&'a Value> {
        path.iter().try_fold(object, |value, key| value.get(key))
    }
    let entries = current
        .pointer("/metadata/managedFields")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut taken = Vec::new();
    let mut omitted = Vec::new();
    let mut retained = BTreeSet::new();
    for entry in entries {
        let Some(owner) = entry.get("manager").and_then(Value::as_str) else {
            continue;
        };
        // An `Update` and an `Apply` of one manager are two owners.
        let mine =
            owner == manager && entry.get("operation").and_then(Value::as_str) == Some("Apply");
        let mut paths = Vec::new();
        if let Some(fields) = entry.get("fieldsV1") {
            leaves(fields, &mut Vec::new(), &mut paths);
        }
        for path in paths {
            let wanted = at(body, &path);
            if wanted.is_none() {
                if mine {
                    omitted.push(path);
                } else {
                    retained.insert(path);
                }
            } else if !mine && wanted != at(current, &path) {
                taken.push((owner.to_owned(), path));
            }
        }
    }
    if !force && !taken.is_empty() {
        return Err(apply_conflict(&taken));
    }
    let mut object = current.clone();
    for path in omitted {
        if !retained.contains(&path) {
            remove_field(&mut object, &path, "");
        }
    }
    json_patch::merge(&mut object, body);
    release(&mut object, &taken);
    Ok(object)
}

/// kube-apiserver's answer to a server-side apply that conflicts with other managers: `409
/// Conflict` with one `FieldManagerConflict` cause per field [k8s-conflict-error].
///
/// [k8s-conflict-error]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/conflict.go
fn apply_conflict(taken: &[OwnedField]) -> ClusterError {
    let causes = taken
        .iter()
        .map(|(manager, path)| StatusCause {
            reason: "FieldManagerConflict".to_owned(),
            message: format!("conflict with {manager:?}"),
            field: path.iter().flat_map(|key| [".", key.as_str()]).collect(),
        })
        .collect();
    ClusterError::Status(
        Status::new(
            409,
            "Conflict",
            format!("Apply failed with {} conflicts", taken.len()),
        )
        .with_details(StatusDetails {
            causes,
            ..StatusDetails::default()
        }),
    )
}

/// Records in `object`'s `metadata.managedFields` that `manager` wrote `body` with `operation`
/// (`Apply`, or `Update` for a create): the manager owns the fields it sets, and no others
/// [k8s-ssa-managers]. Only the fields of mappings (`f:`) are recorded; a list is one field.
///
/// [k8s-ssa-managers]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "fieldsV1 is a trie of field paths with no schema, over an object of any kind"
)]
fn own(object: &mut Value, manager: &str, operation: &str, body: &Value, now: i64) {
    /// The fields of `value`; a mapping is its fields, and an empty one has none.
    fn fields(value: &Value) -> Value {
        let map = value.as_object().into_iter().flatten();
        Value::Object(
            map.map(|(key, child)| (format!("f:{key}"), child, fields(child)))
                .filter(|(_, child, fields)| !child.is_object() || fields != &json!({}))
                .map(|(key, _, fields)| (key, fields))
                .collect(),
        )
    }
    let mut set = body.clone();
    if let Some(map) = set.as_object_mut() {
        map.remove("apiVersion");
        map.remove("kind");
    }
    if let Some(metadata) = set.get_mut("metadata").and_then(Value::as_object_mut) {
        for key in [
            "name",
            "namespace",
            "managedFields",
            "resourceVersion",
            "uid",
        ] {
            metadata.remove(key);
        }
    }
    let entry = json!({
        "manager": manager,
        "operation": operation,
        "time": k8s_openapi::jiff::Timestamp::from_second(now).ok(),
        "fieldsType": "FieldsV1",
        "fieldsV1": fields(&set),
    });
    let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) else {
        return;
    };
    let entries = metadata
        .entry("managedFields")
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(entries) = entries.as_array_mut() {
        entries.retain(|e| {
            e.get("manager").and_then(Value::as_str) != Some(manager)
                || e.get("operation").and_then(Value::as_str) != Some(operation)
        });
        entries.push(entry);
    }
}

/// Records the time of a patch on the entry of `manager`. The entry keeps its fields, and the
/// patched fields stay with their manager.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "managedFields of an object of any kind"
)]
fn record_patch(object: &mut Value, manager: &str, now: i64) {
    let is_update = |e: &&mut Value| {
        e.get("manager").and_then(Value::as_str) == Some(manager)
            && e.get("operation").and_then(Value::as_str) == Some("Update")
    };
    let time = k8s_openapi::jiff::Timestamp::from_second(now).ok();
    match object
        .pointer_mut("/metadata/managedFields")
        .and_then(Value::as_array_mut)
        .and_then(|entries| entries.iter_mut().find(is_update))
        .and_then(Value::as_object_mut)
    {
        Some(entry) => {
            entry.insert("time".to_owned(), json!(time));
        }
        None => own(object, manager, "Update", &json!({}), now),
    }
}

/// A path in the object itself, or in its fields trie with the `f:` prefix.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a map in an object of any kind or its fieldsV1 trie"
)]
fn remove_field(fields: &mut Value, path: &[String], prefix: &str) -> bool {
    let Some(map) = fields.as_object_mut() else {
        return false;
    };
    if let Some((first, rest)) = path.split_first() {
        let key = format!("{prefix}{first}");
        if rest.is_empty()
            || map
                .get_mut(&key)
                .is_some_and(|child| remove_field(child, rest, prefix))
        {
            map.remove(&key);
        }
    }
    map.is_empty()
}

/// Takes the `taken` fields from the managers that owned them, as a forced apply does.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "fieldsV1 is a trie of field paths with no schema, over an object of any kind"
)]
fn release(object: &mut Value, taken: &[OwnedField]) {
    let Some(entries) = object
        .pointer_mut("/metadata/managedFields")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for (manager, path) in taken {
        for entry in entries.iter_mut() {
            if entry.get("manager").and_then(Value::as_str) == Some(manager)
                && let Some(fields) = entry.get_mut("fieldsV1")
            {
                remove_field(fields, path, "f:");
            }
        }
    }
}

/// `document` with the JSON Patch `operations` applied, all or nothing.
///
/// Edge: the object is of any kind, and the patch a JSON Patch.
#[expect(
    clippy::disallowed_types,
    reason = "the object is of any kind, and the patch a JSON Patch"
)]
fn apply_patch(document: &Value, operations: &[Value]) -> Result<Value, ClusterError> {
    let patch: json_patch::Patch = serde_json::from_value(Value::Array(operations.to_vec()))
        .map_err(|_malformed| not_applied())?;
    let mut out = document.clone();
    json_patch::patch(&mut out, &patch).map_err(|_dropped_by_kube_apiserver| not_applied())?;
    Ok(out)
}

/// `current` with the ephemeral containers the JSON Patch `operations` make, as the
/// `ephemeralcontainers` subresource keeps them [k8s-pod-strategy]: every other change is
/// dropped, and `422` when the patch does not apply, a container already there changes or goes,
/// or a new one has no image or a name another container of the pod has.
///
/// [k8s-pod-strategy]: https://github.com/kubernetes/kubernetes/blob/master/pkg/registry/core/pod/strategy.go
///
/// Edge: the Pod is stored as JSON and the patch is a JSON Patch.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the Pod is stored as JSON and the patch is a JSON Patch"
)]
fn with_ephemeral_containers(current: &Value, operations: &Value) -> Result<Value, ClusterError> {
    let operations = operations.as_array().map_or(&[][..], Vec::as_slice);
    let patched = apply_patch(current, operations)?;
    let list = |object: &Value, path: &str| -> Vec<Value> {
        object
            .pointer(path)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let before = list(current, "/spec/ephemeralContainers");
    let after = list(&patched, "/spec/ephemeralContainers");
    if after.len() < before.len() || after.iter().zip(&before).any(|(a, b)| a != b) {
        return Err(invalid(
            "spec.ephemeralContainers: Forbidden: existing ephemeral containers may not be \
             changed",
        ));
    }
    let mut names: BTreeSet<String> = ["/spec/containers", "/spec/initContainers"]
        .iter()
        .flat_map(|path| list(current, path))
        .chain(before.iter().cloned())
        .filter_map(|c| c.get("name")?.as_str().map(str::to_owned))
        .collect();
    for added in after.iter().skip(before.len()) {
        let name = added.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() || !names.insert(name.to_owned()) {
            return Err(invalid(&format!(
                "spec.ephemeralContainers[].name: Duplicate value: {name:?}"
            )));
        }
        if added
            .get("image")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(invalid("spec.ephemeralContainers[].image: Required value"));
        }
    }
    let mut object = current.clone();
    if let Some(spec) = object.get_mut("spec").and_then(Value::as_object_mut) {
        spec.insert("ephemeralContainers".to_owned(), Value::Array(after));
    }
    if let Some(field) = unknown_field("Pod", &object) {
        return Err(invalid(&field));
    }
    Ok(object)
}

/// Refuses a deletion whose preconditions `current` does not meet, as kube-apiserver does: `409
/// Conflict` [k8s-delete-options] [k8s-store].
///
/// [k8s-delete-options]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/
/// [k8s-store]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/registry/generic/registry/store.go
///
/// Edge: the object is of any kind, as stored.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the object is of any kind, as stored"
)]
fn check_preconditions(
    target: &ObjectTarget,
    current: &Value,
    preconditions: &Preconditions,
) -> Result<(), ClusterError> {
    let field = |name: &str| {
        current
            .pointer(&format!("/metadata/{name}"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    for (name, wanted) in [
        ("uid", &preconditions.uid),
        ("resourceVersion", &preconditions.resource_version),
    ] {
        if let Some(wanted) = wanted
            && *wanted != field(name)
        {
            return Err(ClusterError::Status(Status::new(
                409,
                "Conflict",
                format!(
                    "Operation cannot be fulfilled on {} \"{}\": Precondition failed: {name} in \
                     precondition: {wanted}, {name} in object meta: {}",
                    target.plural,
                    target.name,
                    field(name)
                ),
            )));
        }
    }
    Ok(())
}

/// kube-apiserver's answer to a JSON Patch it cannot apply (a failed `test`, a `remove` of a
/// path that is gone): `422 Invalid` with a generic message and no details [k8s-patch-handler],
/// as k3s v1.36.5 sends it.
///
/// [k8s-patch-handler]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go
fn not_applied() -> ClusterError {
    ClusterError::Status(Status::new(
        422,
        "Invalid",
        "the server rejected our request due to an error in our request",
    ))
}

/// kube-apiserver's answer to a JSON Patch whose result is invalid: `422 Invalid` naming the
/// field in its details [k8s-patch-handler].
///
/// [k8s-patch-handler]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go
fn invalid(why: &str) -> ClusterError {
    ClusterError::Status(
        Status::new(422, "Invalid", why).with_details(StatusDetails {
            causes: vec![StatusCause {
                reason: zeabur_model::status::FIELD_VALUE_INVALID.to_owned(),
                message: why.to_owned(),
                field: String::new(),
            }],
            ..StatusDetails::default()
        }),
    )
}

/// The first field of `object` that the schema of `kind` does not know, as strict field
/// validation names it (`strict decoding error: unknown field "spec.x"`); `None` when every
/// field is known or the kind is not one the in-memory cluster types.
///
/// The object is read into its k8s-openapi type, which drops unknown fields, and written back:
/// a field that did not survive is unknown.
///
/// Edge: compares an object of any kind with what its type keeps.
#[expect(
    clippy::disallowed_types,
    reason = "compares an object of any kind with what its type keeps"
)]
fn unknown_field(kind: &str, object: &Value) -> Option<String> {
    /// Edge: the object as its type keeps it.
    #[expect(clippy::disallowed_types, reason = "the object as its type keeps it")]
    fn through<T: DeserializeOwned + Serialize>(object: &Value) -> Result<Value, String> {
        let typed: T = serde_json::from_value(object.clone()).map_err(|e| e.to_string())?;
        serde_json::to_value(typed).map_err(|e| e.to_string())
    }
    /// Edge: compares two objects of any kind.
    #[expect(clippy::disallowed_types, reason = "compares two objects of any kind")]
    fn missing(sent: &Value, kept: &Value, path: &str) -> Option<String> {
        match (sent, kept) {
            (Value::Object(sent), Value::Object(kept)) => sent
                .iter()
                .filter(|(_, value)| !value.is_null())
                .find_map(|(key, value)| {
                    let here = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    kept.get(key)
                        .map_or_else(|| Some(here.clone()), |kept| missing(value, kept, &here))
                }),
            (Value::Array(sent), Value::Array(kept)) => sent
                .iter()
                .zip(kept)
                .enumerate()
                .find_map(|(index, (sent, kept))| missing(sent, kept, &format!("{path}[{index}]"))),
            _ => None,
        }
    }
    let kept = match kind {
        "Deployment" => through::<Deployment>(object),
        "StatefulSet" => through::<StatefulSet>(object),
        "DaemonSet" => through::<DaemonSet>(object),
        "Job" => through::<Job>(object),
        "CronJob" => through::<CronJob>(object),
        "Service" => through::<Service>(object),
        "ConfigMap" => through::<ConfigMap>(object),
        "Secret" => through::<Secret>(object),
        "PersistentVolumeClaim" => through::<PersistentVolumeClaim>(object),
        "Ingress" => through::<Ingress>(object),
        "Namespace" => through::<Namespace>(object),
        _ => return None,
    };
    match kept {
        Ok(kept) => missing(object, &kept, "")
            .map(|field| format!("strict decoding error: unknown field \"{field}\"")),
        Err(error) => Some(error),
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::Secret;

    use super::*;

    fn cluster() -> MemoryCluster {
        let secret: Secret = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "db", "namespace": "shop"}
        }))
        .unwrap();
        MemoryCluster::new(State {
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    secrets: vec![SecretSummary {
                        secret,
                        key_count: 1,
                    }],
                    ..NamespaceObjects::default()
                },
            )]),
            secret_values: BTreeMap::from([(
                "shop/db".to_owned(),
                BTreeMap::from([("password".to_owned(), b"aHVudGVyMg==".to_vec())]),
            )]),
            ..State::default()
        })
    }

    #[tokio::test]
    async fn an_api_that_is_not_served_is_not_installed_even_when_everything_is_refused() {
        let cluster = cluster();
        cluster.update(|s| s.forbid_everything = true);
        let plans = ResourceRef::new("upgrade.cattle.io", "v1", "plans", "Plan");
        assert_eq!(cluster.list_objects(&plans, None).await, Ok(None));
        let secrets = ResourceRef::new("", "v1", "secrets", "Secret");
        assert!(cluster.list_objects(&secrets, Some("shop")).await.is_err());
    }

    #[tokio::test]
    async fn a_cluster_wide_read_can_be_refused_by_resource() {
        let cluster = cluster();
        let node_metrics = ResourceRef::new("metrics.k8s.io", "v1beta1", "nodes", "NodeMetrics");
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "nodes",
                "NodeMetrics",
                false,
            ));
            s.forbidden_resources.insert(node_metrics.key());
        });
        assert_eq!(
            cluster
                .list_objects(&node_metrics, None)
                .await
                .unwrap_err()
                .code(),
            Some(403)
        );
        assert_eq!(
            cluster.serves("metrics.k8s.io/v1beta1").await,
            Ok(Some(true))
        );
    }

    #[tokio::test]
    async fn a_typed_find_decodes_the_object_and_says_none_for_a_missing_one() {
        use k8s_openapi::api::core::v1::ConfigMap;

        use crate::ClusterExt as _;

        let config_map: ConfigMap = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "settings", "namespace": "shop"},
            "data": {"key": "value"}
        }))
        .unwrap();
        let cluster = cluster();
        cluster.update(|s| {
            if let Some(objects) = s.objects.get_mut("shop") {
                objects.config_maps.push(config_map);
            }
        });
        let found = cluster
            .find::<ConfigMap>(Some("shop"), "settings")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            found.data.unwrap().get("key").map(String::as_str),
            Some("value")
        );
        assert_eq!(
            cluster.find::<ConfigMap>(Some("shop"), "other").await,
            Ok(None)
        );
    }
}
