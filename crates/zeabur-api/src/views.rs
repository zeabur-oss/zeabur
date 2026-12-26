//! The JSON the API returns.
//!
//! # Shapes
//!
//! Three rules give every response the same shape [aip-131] [aip-132]:
//!
//! - **A get returns the resource itself.** No `{project: …}` wrapper: the project, service or
//!   resource is the body, and what the person could not read (`unreadable`) is a field of it.
//! - **A list returns `{items}`** with every item, wrapped so that fields can be added next to
//!   them. Event lists return the newest `limit` and count every match in `totalSize` (see the
//!   `query` module).
//! - **Every value names the object it came from** with one type, [`ObjectReference`]: the
//!   projection's values, events, logs, ConfigMaps, Secrets and projects alike. Responses that
//!   stand alone carry a complete reference (`apiVersion`, `kind`, `namespace`, `name`).
//!
//! Every top-level node also has an `id` in the shape of its API path ([`zeabur_model::id`]), and
//! times are absolute RFC 3339 strings, never relative ("3m ago"), so that a client can compare and
//! sort them.
//!
//! [aip-131]: https://google.aip.dev/131
//! [aip-132]: https://google.aip.dev/132

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Status};
use zeabur_kube::ClusterError;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::readiness::{Condition, Readiness};
use zeabur_model::{
    AccessReview, Health, Listed, Loaded, ObjectReference, Project, ProjectDetails, ProjectHealth,
    ResourceList, WorkloadKind,
};

/// kube-apiserver's answer to `request`, which failed, naming the resource in `details` as
/// `NewForbidden` does when the answer did not.
pub(crate) fn refused(request: Denied, status: Status) -> Status {
    zeabur_kube::Unreadable { request, status }.into_status()
}

/// Why `request` gave nothing to read.
pub(crate) fn unread(request: Denied, error: ClusterError) -> Status {
    refused(request, status_of(error))
}

/// kube-apiserver's answer to a read that failed, or that there was none.
pub(crate) fn status_of(error: ClusterError) -> Status {
    match error {
        ClusterError::Status(status) => status,
        ClusterError::Transport(_) => {
            Status::new(503, "ServiceUnavailable", "Cannot reach kube-apiserver.")
        }
        ClusterError::Decode(_) => Status::new(
            502,
            "BadGateway",
            "Cannot read the response from kube-apiserver.",
        ),
        ClusterError::InvalidName(_) => Status::new(404, "NotFound", "Invalid resource name."),
    }
}

/// Who the cluster says the person is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WhoAmI {
    /// User name.
    pub username: String,
    /// The name to show: the display name, else `username` without the Zeabur Identity prefix.
    pub display_name: String,
    /// Groups.
    pub groups: Vec<String>,
    /// Signed in with Zeabur Identity, whose roles the interface can name.
    pub member: bool,
    /// In Zeabur Identity's admins group.
    pub admin: bool,
}

/// The cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Cluster {
    /// What to call the cluster, never kube-apiserver's address (see
    /// `crate::settings::cluster_name`).
    pub name: String,
    /// Where `name` comes from.
    pub name_source: crate::settings::cluster_name::NameSource,
    /// kube-apiserver's version (`gitVersion`, such as `v1.36.5+k3s1`).
    pub kubernetes_version: String,
    /// The distribution, when the version names one: `k3s`, `rke2` or `kubesolo`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distribution: Option<String>,
    /// How a new service's public URL is made.
    pub domains: crate::settings::DomainSettings,
    /// Where a service deployed from Git keeps its images.
    pub builds: crate::settings::BuildSettings,
    /// What you may change in the cluster itself.
    pub can: ClusterRights,
}

/// What the person may change in the cluster itself, one cluster-wide `SelfSubjectAccessReview`
/// per action. A binding in one namespace, even of `cluster-admin`, allows none of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterRights {
    /// Change nodes (labels, taints, cordon): `patch` on nodes.
    pub change_nodes: AccessReview,
    /// Remove nodes: `delete` on nodes.
    pub delete_nodes: AccessReview,
    /// Set up Velero backups: `create` on `schedules.velero.io` in every namespace. The backups
    /// page asks again in Velero's own namespace.
    pub change_backups: AccessReview,
}

impl ClusterRights {
    /// Asks `cluster` for each right.
    pub async fn read(cluster: &dyn zeabur_kube::Cluster) -> Self {
        let review = |verb: &str, group: &str, resource: &str| {
            Denied::new(verb, group, resource, None, None)
        };
        let nodes = review("patch", "", "nodes");
        let delete_nodes = review("delete", "", "nodes");
        let schedules = review("create", "velero.io", "schedules");
        let (nodes, delete_nodes, schedules) = futures_util::join!(
            cluster.review_access(&nodes),
            cluster.review_access(&delete_nodes),
            cluster.review_access(&schedules)
        );
        Self {
            change_nodes: nodes.into(),
            delete_nodes: delete_nodes.into(),
            change_backups: schedules.into(),
        }
    }
}

/// Zeabur itself: its version, and what the interface needs to say how to upgrade it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburVersion {
    /// Zeabur's version, such as `0.1.1`; in local mode, `zeaburctl`'s.
    pub version: String,
    /// Whether the interface compares it with GitHub's releases (`GET /cluster/zeabur/upgrade`).
    pub update_check: bool,
    /// How Zeabur was installed; absent when the person may not read what tells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_by: Option<InstallMethod>,
}

/// Whether a newer Zeabur than [`ZeaburVersion::version`] is out, from GitHub's releases as the
/// server read them last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburUpgrade {
    /// Absent when none is out, or while the update check is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newer: Option<ZeaburNewer>,
}

/// A newer release than the running one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburNewer {
    /// The newest normal release, or the newest pre-release when the running version is one.
    pub latest: ZeaburRelease,
    /// The newer normal releases that fix vulnerabilities, newest first: the running version has
    /// them.
    pub security: Vec<ZeaburRelease>,
    /// Red while a release fixes vulnerabilities the running version has, else amber.
    pub health: Health,
    /// The commands that upgrade to `latest`, where the way Zeabur was installed has them; empty
    /// otherwise.
    pub upgrade: Vec<String>,
}

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburRelease {
    /// The tag without its `v`, such as `0.1.2`.
    pub version: String,
    /// Its page on GitHub, with the release notes.
    pub url: String,
    /// GitHub marks it a pre-release.
    pub prerelease: bool,
    /// Its notes have a `### Security` section: it fixes vulnerabilities.
    pub security: bool,
}

/// How Zeabur was installed, which says how to upgrade it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InstallMethod {
    /// A Helm release.
    Helm,
    /// An Argo CD Application.
    ArgoCd,
    /// A Flux `Kustomization` or `HelmRelease`.
    Flux,
    /// `zeaburctl ui` on a person's computer.
    Zeaburctl,
}

/// The API server's readiness, from the replica that answered (see `crate::cluster::health`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterHealth {
    /// `cluster/health`.
    pub id: String,
    /// How many checks ran.
    pub checks: usize,
    /// The checks that failed, in the API server's order.
    pub failing: Vec<FailingCheck>,
    /// The leader leases of kube-scheduler and kube-controller-manager that exist and may be
    /// read, in that order.
    pub leaders: Vec<LeaderLease>,
}

/// A readiness check that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FailingCheck {
    /// The check's name (`etcd`, `poststarthook/crd-informer-synced`).
    pub name: String,
    /// What the API server gave as the reason; it withholds most (`reason withheld`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A component's leader lease in `kube-system`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaderLease {
    /// The Lease.
    pub origin: ObjectReference,
    /// `kube-scheduler` or `kube-controller-manager`.
    pub component: String,
    /// When the leader last renewed the lease.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renewed_at: Option<Timestamp>,
    /// Renewed within its duration: a replica is leading.
    pub current: bool,
}

/// What a project in the list holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectWorkloads {
    /// How many of its services and databases are healthy, rolling out, warning or failing.
    pub health: ProjectHealth,
    /// Nothing in it is meant to run: every service is scaled to zero,
    /// every task suspended and every database paused.
    #[serde(default)]
    pub paused: bool,
    /// Its services with their health: sorted by kind, then name, as in the project document.
    pub services: Vec<ServiceSummary>,
    /// The hosts its Ingresses and `HTTPRoute`s serve, the main one first: the one with the fewest
    /// labels, then the shortest. A wildcard is not listed. Not read: none was found, and the
    /// Ingresses or the `HTTPRoute`s could not be read.
    pub domains: Listed<ProjectDomain>,
    /// When a person or a tool last changed one of its services, as its timeline says; when it was
    /// created, if none did later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<Timestamp>,
    /// What could not be read. `health` does not count it: a kind of workload, the pods, the
    /// builds or the databases. Or `domains` has only the others: the Ingresses, the
    /// `HTTPRoute`s.
    pub errors: Vec<Status>,
}

/// A host that serves a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDomain {
    /// The host.
    pub host: String,
    /// Its address: `http` only when an Ingress serves it without TLS. For an `HTTPRoute` the
    /// Gateway's listener decides, so it is `https`.
    pub url: String,
}

/// A project in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    /// `projects/<name>`.
    pub id: String,
    /// The namespace.
    pub origin: ObjectReference,
    /// The project's name: its namespace's name.
    pub name: String,
    /// Whether the namespace carries Zeabur's project label. Any namespace can be opened; adopting
    /// it only adds the label.
    pub adopted: bool,
    /// It holds the cluster's own components: Kubernetes' (`kube-` prefix), Zeabur's, or a
    /// platform component's (label `zeabur.com/platform`).
    pub system: bool,
    /// The name, description and icon given to it (its namespace's annotations).
    #[serde(flatten)]
    pub details: ProjectDetails,
    /// Its services and their health, or why its workloads were not read. Only for adopted
    /// projects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workloads: Option<Loaded<ProjectWorkloads>>,
    /// Its namespace is being deleted (`Terminating`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleting: bool,
    /// Whether the person may list its pods, so that its page has something to show. Only for
    /// namespaces that are not projects: those say in `workloads` what could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_read: Option<AccessReview>,
}

/// One service of a project in the list: which it is, how healthy and why, without its
/// containers, variables or configuration (those are in the project document).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSummary {
    /// `projects/<project>/services/<kind>/<name>`.
    pub id: String,
    /// The workload's kind.
    pub kind: WorkloadKind,
    /// The workload's name.
    pub name: String,
    /// The service's explicit display name, from the workload's display-name annotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The workload's `app.kubernetes.io/name` label, the default title before its resource name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    /// Its health, by the rule the project counts use.
    pub health: Health,
    /// Ready replicas (succeeded pods for a Job); absent for a CronJob.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<i32>,
    /// Desired replicas (completions for a Job); absent for a CronJob.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desired: Option<i32>,
    /// Restarts, summed over its pods.
    pub restarts: i32,
    /// Why its first failing pod fails, as `kubectl get pods` shows it (`CrashLoopBackOff`);
    /// absent when no pod fails or the kubelet gives no reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The projects (namespaces) the person may list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectList {
    /// Adopted projects first, then the other namespaces, each sorted by name.
    pub items: Vec<ProjectSummary>,
    /// Whether the person may create a project (`create` on `namespaces`, cluster-wide).
    pub can_create: AccessReview,
}

/// A project: its services, the resources they use and how they relate, read as the person.
///
/// The one document a client needs for a project: the service, variables and objects views are
/// cut from it rather than read again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDocument {
    /// `projects/<name>`.
    pub id: String,
    /// The projection.
    #[serde(flatten)]
    pub project: Project,
    /// Something in it is on its way: a service rolls out, a replica that should run is not up, a
    /// build runs, or its new image is about to reach its service. A client reads the project
    /// again soon, and only then on a timer.
    pub in_progress: bool,
    /// Kinds the person could not list; the projection is missing what they hide.
    pub errors: Vec<Status>,
    /// What the integrations add, by module; a module whose API is not served adds nothing.
    pub extensions: ProjectExtensions,
}

impl ProjectDocument {
    /// Why the project's `resource` (`services`, `deployments.apps`) did not read.
    pub(crate) fn unread(&self, resource: &str) -> Option<&Status> {
        self.errors.iter().find(|e| e.resource() == resource)
    }
}

/// What integrations add to a project document, one member per module.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectExtensions {
    /// Who may reach each service, from the project's NetworkPolicy objects. Whether the
    /// cluster's network plugin enforces them is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_policy: Option<zeabur_modules::network_policy::Reachability>,
}

/// One event about an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventView {
    /// `projects/<project>/events/<name>`.
    pub id: String,
    /// The Event object itself.
    pub origin: ObjectReference,
    /// The object the event is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regarding: Option<ObjectReference>,
    /// `Normal` or `Warning`.
    pub r#type: String,
    /// Machine-readable reason (`BackOff`, `Pulled`, …).
    pub reason: String,
    /// What happened, as the component reported it.
    pub note: String,
    /// How many times it happened.
    pub count: i32,
    /// When it last happened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<Timestamp>,
    /// The component that reported it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reporter: Option<String>,
    /// What went wrong. Absent for a `Normal` event, except the one with which the kubelet waits
    /// before it pulls an image again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<WarningKind>,
}

/// What an event says went wrong, from its reason. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WarningKind {
    /// A container keeps crashing.
    CrashLoop,
    /// An image cannot be pulled.
    ImagePull,
    /// A pod waits for a node.
    Unschedulable,
    /// Anything else.
    Other,
}

impl WarningKind {
    /// What the event with `reason` and `note` says went wrong. The kubelet gives `BackOff` to a
    /// pull and to a restart alike, and `Failed` to a pull and to a container that cannot start,
    /// so the note tells which (`pkg/kubelet/images/image_manager.go`, Kubernetes v1.34.2).
    #[must_use]
    pub fn of(reason: &str, note: &str) -> Self {
        match reason {
            "BackOff" if note.starts_with("Back-off pulling image") => Self::ImagePull,
            "BackOff" | "CrashLoopBackOff" => Self::CrashLoop,
            "Failed" if pull_failed(note) => Self::ImagePull,
            "ErrImagePull" | "ImagePullBackOff" | "ErrImageNeverPull" | "InspectFailed" => {
                Self::ImagePull
            }
            "FailedScheduling" => Self::Unschedulable,
            _ => Self::Other,
        }
    }
}

/// Whether the note of a `Failed` event is about an image: the pull itself, or the container that
/// waits for it (`pkg/kubelet/images/types.go`, Kubernetes v1.34.2).
fn pull_failed(note: &str) -> bool {
    note.starts_with("Failed to pull image")
        || note.strip_prefix("Error: ").is_some_and(|error| {
            [
                "ErrImagePull",
                "ImagePullBackOff",
                "ImageInspectError",
                "ErrImageNeverPull",
                "InvalidImageName",
            ]
            .iter()
            .any(|known| error.starts_with(known))
        })
}

/// Events of a project, the newest `limit` of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventList {
    /// Newest first (by `lastSeenAt`, events without one last), then by name.
    pub items: Vec<EventView>,
    /// How many events matched, also those past `limit`.
    pub total_size: usize,
}

/// A snapshot of a container's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogSnapshot {
    /// The pod (and container, as `fieldPath`).
    pub origin: ObjectReference,
    /// The lines, oldest first.
    pub lines: Vec<String>,
}

/// A ConfigMap, in full: ConfigMaps hold configuration, not secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMapView {
    /// `projects/<project>/resources/configmap/<name>`.
    pub id: String,
    /// The ConfigMap.
    pub origin: ObjectReference,
    /// Its text values.
    pub data: BTreeMap<String, String>,
    /// Keys holding binary data (not shown).
    pub binary_keys: Vec<String>,
}

/// The ConfigMaps of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMapList {
    /// Sorted by name.
    pub items: Vec<ConfigMapView>,
}

/// One value of a revealed Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecretValue {
    /// The value: text as is, binary data as base64.
    pub value: String,
    /// `utf-8` or `base64`.
    pub encoding: String,
}

/// A Secret's values, shown because the person asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RevealedSecret {
    /// The Secret.
    pub origin: ObjectReference,
    /// Its values by key.
    pub values: BTreeMap<String, SecretValue>,
}

/// The keys of one Secret, without its values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecretKeys {
    /// The Secret's name.
    pub name: String,
    /// The keys of its `data` and `stringData`, sorted.
    pub keys: Vec<String>,
}

/// The Secrets of a project by name and keys, never their values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecretKeysList {
    /// Sorted by name. Helm release Secrets and service account tokens are left out.
    pub items: Vec<SecretKeys>,
}

/// Which capabilities the cluster has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityList {
    /// Zeabur Catalog's commit.
    pub catalogue_commit: String,
    /// Each capability, sorted by name: existing (with evidence) or not (with what to install).
    pub items: Vec<zeabur_catalog::Capability>,
}

/// A node taint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Taint {
    /// Its key.
    pub key: String,
    /// Its value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// `NoSchedule`, `PreferNoSchedule` or `NoExecute`.
    pub effect: String,
}

impl From<&zeabur_kube::k8s_openapi::api::core::v1::Taint> for Taint {
    fn from(taint: &zeabur_kube::k8s_openapi::api::core::v1::Taint) -> Self {
        Self {
            key: taint.key.clone(),
            value: taint.value.clone().filter(|v| !v.is_empty()),
            effect: taint.effect.clone(),
        }
    }
}

/// A node: its roles, health, versions and capacity.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeView {
    /// `cluster/nodes/<name>`.
    pub id: String,
    /// The Node.
    pub origin: ObjectReference,
    /// Its name.
    pub name: String,
    /// Its roles (`control-plane`, `etcd`, …), from `node-role.kubernetes.io/<role>` labels;
    /// empty for a plain worker.
    pub roles: Vec<String>,
    /// Its kstatus readiness.
    pub readiness: Readiness,
    /// Its `status.conditions`, as the kubelet writes them.
    pub conditions: Vec<Condition>,
    /// Cordoned: new pods are not scheduled here (`spec.unschedulable`).
    pub cordoned: bool,
    /// Its taints.
    pub taints: Vec<Taint>,
    /// The labels people gave it. Those of Kubernetes and its distribution are left out.
    pub labels: BTreeMap<String, String>,
    /// It takes only pods that tolerate a taint someone set (`NoSchedule` or `NoExecute`), not one
    /// Kubernetes sets for a condition or a cordon.
    pub restricted: bool,
    /// Its address inside the cluster's network (`InternalIP`), when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub internal_ip: Option<String>,
    /// The kubelet's version.
    pub kubelet_version: String,
    /// The operating system image.
    pub os_image: String,
    /// The kernel version.
    pub kernel_version: String,
    /// The CPU architecture (`arm64`, `amd64`).
    pub architecture: String,
    /// The container runtime (`containerd://2.1.4-k3s1`).
    pub container_runtime: String,
    /// What pods may use: capacity less what is reserved for the system.
    pub allocatable: ResourceList,
    /// The machine's capacity.
    pub capacity: ResourceList,
    /// What the pods placed here request, with their count; absent when pods cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests: Option<ResourceList>,
    /// What the pods placed here may use at most (containers without a limit add nothing);
    /// absent when pods cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<ResourceList>,
    /// The pods placed here that maintenance would move (all but a DaemonSet's, static pods'
    /// mirrors, finished pods and those in `pinnedPods`); absent when pods, or the
    /// PersistentVolumes their claims use, cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movable_pods: Option<u64>,
    /// How many of those are being deleted; absent when `movablePods` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaving_pods: Option<u64>,
    /// Pods maintenance leaves here because a volume they use is only on this node, not counted
    /// in `movablePods`; absent when `movablePods` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_pods: Option<u64>,
    /// What it uses now, from metrics-server (approximate, for autoscaling); absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ResourceList>,
    /// Its memory by who uses it, from metrics-server; absent without node and pod metrics, or
    /// when pods or namespaces cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemorySplit>,
    /// The kubelet's filesystem (`nodefs`), where pods' logs, writable layers and `emptyDir`
    /// volumes live, from the metrics store; absent when the store has no value for this node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskUsage>,
    /// When it joined the cluster.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// What is wrong with it, worst first.
    pub issues: Vec<crate::cluster::node_health::NodeIssue>,
}

/// A node's memory by who uses it (see `cluster::memory_split`). The parts add up to the
/// node's capacity.
#[expect(
    clippy::struct_field_names,
    reason = "the API names every byte count with its unit"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemorySplit {
    /// The operating system, the kubelet and the container runtime: what the node uses less
    /// what its pods use.
    pub system_bytes: u64,
    /// Pods outside projects: Zeabur, its components and Kubernetes' own.
    pub components_bytes: u64,
    /// Pods in projects.
    pub services_bytes: u64,
    /// Capacity less what the node uses.
    pub free_bytes: u64,
}

/// A filesystem's size and use.
#[expect(
    clippy::struct_field_names,
    reason = "the API names every byte count with its unit"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiskUsage {
    /// Its size.
    pub capacity_bytes: u64,
    /// In use.
    pub used_bytes: u64,
    /// Free to use; can be less than size less use where the filesystem keeps some back.
    pub available_bytes: u64,
}

/// The cluster's totals over every node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeTotals {
    /// Allocatable.
    pub allocatable: ResourceList,
    /// The machines' capacity, which memory use is measured against.
    pub capacity: ResourceList,
    /// Requested; absent when pods cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests: Option<ResourceList>,
    /// Limits; absent when pods cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<ResourceList>,
    /// In use; absent without metrics-server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ResourceList>,
    /// The nodes' root filesystems together; absent when none could be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskUsage>,
}

/// How much of the pods were read for the requests. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PodScan {
    /// Every pod.
    Complete,
    /// The read stopped at its limit: the sums are lower than the truth.
    Partial,
    /// Pods could not be listed cluster-wide.
    Unreadable,
}

impl PodScan {
    /// How much of the pods `pods` holds; `None` when they could not be listed.
    pub(crate) const fn of(pods: Option<&zeabur_kube::ClusterPods>) -> Self {
        match pods {
            None => Self::Unreadable,
            Some(p) if p.truncated => Self::Partial,
            Some(_) => Self::Complete,
        }
    }
}

/// The nodes, with the cluster's totals.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeList {
    /// Sorted by name.
    pub items: Vec<NodeView>,
    /// Totals over every node.
    pub totals: NodeTotals,
    /// How much of the pods the requests come from.
    pub pod_scan: PodScan,
    /// How many unfinished pods were read.
    pub pods_scanned: usize,
    /// Why no node has `usage`, when metrics-server was not read: `404` when it is not installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_error: Option<Status>,
    /// Why no node has `disk`, when the metrics store was not read: `404` when there is none.
    /// Without it, a node that has no `disk` is one the store has no values for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_error: Option<Status>,
    /// What else could not be read.
    pub errors: Vec<Status>,
    /// The thresholds the nodes are judged by.
    pub thresholds: crate::cluster::node_health::NodeThresholds,
    /// Each kind of issue over every node that has it, worst first.
    pub attention: Vec<crate::cluster::node_health::NodeIssueGroup>,
    /// The nodes' names, worst first.
    pub worst_first: Vec<String>,
    /// The node the totals would hide: the worst one, when there is more than one node and its
    /// worst issue takes services down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst: Option<String>,
}

/// The cluster's own version and what it calls for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Upgrades {
    /// `cluster/upgrades`.
    pub id: String,
    /// kube-apiserver's version.
    pub kubernetes_version: String,
    /// `k3s`, `rke2` or `kubesolo`, when the version names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distribution: Option<String>,
    /// `1.34`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor: Option<String>,
    /// That minor's support window, from Zeabur's bundled table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<zeabur_catalog::versions::Release>,
    /// When the bundled table was copied from the Kubernetes schedule.
    pub data_copied_on: zeabur_kube::k8s_openapi::jiff::civil::Date,
    /// Every state that applies, most severe first. An open set.
    pub states: Vec<zeabur_catalog::versions::UpgradeState>,
    /// The one state the cluster's header and Home show: the most severe that shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<zeabur_catalog::versions::UpgradeFinding>,
    /// The states someone has to act on, red and amber, most severe first.
    pub attention: Vec<zeabur_catalog::versions::UpgradeFinding>,
    /// A newer build of the same minor, from system-upgrade-controller's Plans; absent when no
    /// Plan resolved a newer version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    /// The next minor's build a Plan resolved, or the next minor alone (`v1.35`) when the Plan is
    /// further ahead (upgrade one minor at a time); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_minor: Option<String>,
    /// Nodes whose kubelet minor differs from kube-apiserver's.
    pub skew: Vec<zeabur_catalog::versions::NodeSkew>,
    /// Nodes system-upgrade-controller is upgrading now.
    pub upgrading: Vec<String>,
    /// What could not be read (nodes, Plans); the rest is still right.
    pub errors: Vec<Status>,
}

/// One event of the whole cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEventView {
    /// The event.
    #[serde(flatten)]
    pub event: EventView,
    /// The service the event is about: the workload itself, or the one its pod or `ReplicaSet`
    /// runs for. Absent for any other object, and for one whose pods are gone or may not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<ObjectReference>,
}

/// Events of the whole cluster, the newest `limit` of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEventList {
    /// Newest first (by `lastSeenAt`, events without one last), then by namespace and name.
    pub items: Vec<ClusterEventView>,
    /// How many events matched, also those past `limit`.
    pub total_size: usize,
    /// The namespaces of the objects with events of the type asked for, whatever the other
    /// filters; sorted.
    pub namespaces: Vec<String>,
    /// The kinds of the objects those events are about; sorted.
    pub kinds: Vec<String>,
    /// Their reasons; sorted.
    pub reasons: Vec<String>,
    /// `true` when the cluster holds more events than Zeabur read (5,000): older ones may be
    /// missing.
    pub partial: bool,
}

#[cfg(test)]
mod tests {
    use super::WarningKind;

    #[test]
    fn a_warning_folds_by_its_reason_and_a_shared_reason_by_its_note() {
        for (reason, note, expected) in [
            (
                "BackOff",
                "Back-off pulling image \"x\"",
                WarningKind::ImagePull,
            ),
            (
                "BackOff",
                "Back-off restarting failed container image-resizer in pod web-0",
                WarningKind::CrashLoop,
            ),
            (
                "Failed",
                "Failed to pull image \"x\": denied",
                WarningKind::ImagePull,
            ),
            ("Failed", "Error: ErrImagePull", WarningKind::ImagePull),
            ("Failed", "Error: ImagePullBackOff", WarningKind::ImagePull),
            (
                "Failed",
                "Error: secret \"db\" not found",
                WarningKind::Other,
            ),
            ("ErrImagePull", "", WarningKind::ImagePull),
            ("FailedScheduling", "", WarningKind::Unschedulable),
            ("FailedMount", "", WarningKind::Other),
        ] {
            assert_eq!(WarningKind::of(reason, note), expected, "{reason}: {note}");
        }
    }
}
