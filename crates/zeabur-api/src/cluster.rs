//! The cluster: its version, nodes and capacity, upgrades, events and installed capabilities.
//!
//! # One section, one endpoint, one permission
//!
//! The cluster overview is made of sections that load on their own, so a person who may read
//! some of the cluster still sees those parts. Each endpoint reads only what its section needs,
//! and a refusal of its main read is its own `403`, naming the rule to ask for:
//!
//! | Endpoint | Reads (as the person) | Needs |
//! |---|---|---|
//! | `GET /cluster` | `/version` | nothing: every signed-in person (`system:public-info-viewer`) |
//! | `GET /cluster/zeabur` | Zeabur's Deployment | nothing; without them, how Zeabur was installed is not known |
//! | `GET /cluster/zeabur/upgrade` | nothing in the cluster: GitHub's releases, at most once an hour (see [`upgrade`]) | nothing: every signed-in person |
//! | `GET /cluster/upgrades` | `/version`; nodes and Plans when allowed | nothing; nodes and Plans add skew and progress |
//! | `GET /cluster/nodes` | nodes; pods, node metrics and the metrics store when allowed | `list nodes`; `list pods` (all namespaces) for requests; `list nodes.metrics.k8s.io` for usage; `list pods.metrics.k8s.io` and `list namespaces` for the memory split; `get` on the metrics store's `services/proxy` for disks |
//! | `GET /cluster/usage` | pods, all namespaces; pod metrics and namespaces when allowed | `list pods` (all namespaces); `list pods.metrics.k8s.io` for usage; `list namespaces` to tell projects apart (see [`usage`]) |
//! | `GET /cluster/health` | `/readyz?verbose`; the scheduler's and controller manager's leases when allowed | nothing: every signed-in person (`system:public-info-viewer`); `get leases.coordination.k8s.io` in `kube-system` adds the leases |
//! | `GET /cluster/events` | `events.k8s.io` events, all namespaces; pods when allowed | `list events.events.k8s.io`; `list pods` (all namespaces) to name the service of a pod |
//! | `GET /cluster/alerts` | Falco's `ClusterPolicyReport`s (`zeabur_modules::falco`) | `list clusterpolicyreports.wgpolicyk8s.io`; refused or not installed is a state, not an error |
//! | `GET /cluster/config-reload` | Deployments' metadata, all namespaces; Reloader's Deployment | nothing: `unknown` when refused (see [`config_reload`]) |
//! | `GET /cluster/capabilities` | CRDs, APIServices, classes, `HelmChart`s, Helm release Secrets' labels, workloads; by name, the `HelmChartConfig` CRD and objects of installed components | all of them: in practice a cluster administrator; [`admin_asks`] writes the role |
//!
//! The page shows the cluster itself, not its projects: Home lists those from `GET /projects`
//! (`list namespaces`). One ClusterRole covers the cluster page and Home except the components:
//!
//! ```yaml
//! apiVersion: rbac.authorization.k8s.io/v1
//! kind: ClusterRole
//! metadata: {name: zeabur-cluster-overview}
//! rules:
//!   - apiGroups: [""]
//!     resources: [nodes, namespaces, pods]
//!     verbs: [list]
//!   - apiGroups: [events.k8s.io]
//!     resources: [events]
//!     verbs: [list]
//!   - apiGroups: [metrics.k8s.io]
//!     resources: [nodes, pods]
//!     verbs: [list]
//!   - apiGroups: [upgrade.cattle.io]
//!     resources: [plans]
//!     verbs: [list]
//! ```
//!
//! Disk use also needs the metrics store, which a Role in its own namespace grants (`get` on
//! `services/proxy`, see `crate::services::metrics` for who should have it).
//!
//! # Bounded reads
//!
//! The cluster-wide pod and event lists stop at 5,000 items and say so (`podScan: partial`,
//! `partial: true`), so a very large cluster gives a partial answer quickly rather than a slow
//! one (see `zeabur_kube`'s cluster-wide reads).

pub mod admin_asks;
pub mod backup_download;
pub mod backup_projects;
pub mod backups;
pub mod capacity;
pub mod catalog;
pub mod component_health;
pub mod component_users;
pub mod components;
pub mod config_reload;
pub mod crowdsec;
pub(crate) mod disks;
pub mod github_app;
pub(crate) mod health;
pub mod issuers;
pub mod maintenance;
pub(crate) mod memory_split;
pub mod modules;
pub mod node_health;
pub mod node_manifest;
pub mod node_services;
pub mod node_shells;
pub mod object_store;
pub mod project_usage;
pub mod restore_copy;
pub mod s3;
pub mod s3_destinations;
pub mod store_fences;
pub mod templates;
pub mod tools;
pub mod upgrade;
pub mod usage;
pub(crate) mod zeabur;

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use capacity::Amount;
use zeabur_catalog::versions::{self, Inputs, PlanStatus};
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::Node;
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use zeabur_kube::k8s_openapi::jiff::tz::TimeZone;
use zeabur_kube::{ClusterError, ClusterExt as _, ClusterPod, DynamicObject, PodWorkload};
use zeabur_model::readiness::{self, Condition, GenericStatus};
use zeabur_model::{Health, ObjectReference, ResourceList};
use zeabur_modules::Reading;

use crate::error::{ApiError, Problems, list_read, list_read_of_key};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::projects::events::{EventKey, event_key, event_view, last_seen, newest_first};
use crate::query::{EventQuery, LimitParams};
use crate::settings::cluster_name;
use crate::views::{
    CapabilityList, Cluster, ClusterEventList, ClusterEventView, ClusterHealth, DiskUsage,
    NodeList, NodeTotals, NodeView, PodScan, Taint, Upgrades,
};

/// The most pods or events a cluster-wide read takes.
pub(crate) const WIDE_LIMIT: usize = 5_000;

/// The distribution a kube-apiserver version names (`v1.36.5+k3s1`), as the API names it.
pub(crate) fn distribution(version: &str) -> Option<String> {
    if version.contains("+k3s") {
        Some("k3s".to_owned())
    } else if version.contains("+rke2") {
        Some("rke2".to_owned())
    } else if version.contains("+kubesolo") {
        Some("kubesolo".to_owned())
    } else {
        None
    }
}

/// Whether a public port of this cluster can be limited to the IP addresses a person names
/// (`loadBalancerSourceRanges`).
///
/// It is where the load balancer the distribution brings reaches the pods only past a check of
/// the list: `ServiceLB` on k3s and RKE2 [klipper-lb], and the node address `KubeSolo` gives the
/// Service, which kube-proxy checks. Another cluster's load balancer is not known to keep to it
/// [k8s-source-ranges].
///
/// [klipper-lb]: https://github.com/k3s-io/klipper-lb/blob/v0.4.18/entry
/// [k8s-source-ranges]: https://kubernetes.io/docs/reference/kubernetes-api/service-resources/service-v1/#ServiceSpec
pub(crate) fn limits_port_sources(version: &str) -> bool {
    distribution(version).is_some()
}

/// A forbidden answer told as the rule to ask for, naming the refused `read`; other problems as
/// they are.
fn refused(error: ClusterError, what: &str, rule: &str, read: Denied) -> ApiError {
    let mut problem = error.into_problem(what);
    if problem.kind == Kind::Forbidden {
        problem.deny(read);
        format!("You do not have permission to read {what}.").clone_into(&mut problem.detail);
        problem.fix_for_occasion(
            format!(
                "Ask a cluster administrator for {rule}, for example with a ClusterRole granting \
                 it and a ClusterRoleBinding to you."
            ),
            zeabur_core::message::Message::new("problem.forbidden.fix.askForRule")
                .with("rule", rule),
        );
    }
    ApiError::from(problem)
}

/// A refusal of an optional read as an unreadable entry; any other error as it is.
fn optional<T>(
    result: Result<T, ClusterError>,
    request: Denied,
    unreadable: &mut Vec<Status>,
) -> Result<Option<T>, ClusterError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            unreadable.push(error.into_unreadable(request)?.into());
            Ok(None)
        }
    }
}

/// The cluster: its name and where that comes from, kube-apiserver's version and distribution.
/// Readable by every signed-in person; the name may come from the nodes when they may list them.
/// `can` is one cluster-wide `SelfSubjectAccessReview` per action (`views::ClusterRights`).
#[utoipa::path(get, path = "/api/v1/cluster", tag = "cluster", operation_id = "getCluster",
    responses((status = 200, body = Cluster), Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    headers: HeaderMap,
) -> Result<Json<Cluster>, ApiError> {
    let (version, can, (suffixes, ..)) = futures_util::future::join3(
        cluster.version(),
        crate::views::ClusterRights::read(cluster.as_ref()),
        crate::settings::domains::effective(cluster.as_ref(), &state.settings),
    )
    .await;
    let version = version.map_err(|e| ApiError::from(e.into_problem("the cluster's version")))?;
    let named = cluster_name::resolve(cluster.as_ref(), &state.settings, &headers).await;
    Ok(Json(Cluster {
        name: named.name,
        name_source: named.source,
        distribution: distribution(&version),
        limits_port_sources: limits_port_sources(&version),
        kubernetes_version: version,
        domains: crate::settings::DomainSettings {
            suffixes: suffixes
                .iter()
                .map(|suffix| crate::settings::domains::dashed_suffix(suffix))
                .collect(),
            ..state.settings.domains.clone()
        },
        builds: state.settings.builds.clone(),
        can,
    }))
}

/// The API server's readiness checks, of the replica that answered, with only the failing ones
/// named, and the scheduler's and controller manager's leader leases when the person may read
/// them (see [`mod@health`]). `403` when `/readyz` is refused.
#[utoipa::path(get, path = "/api/v1/cluster/health", tag = "cluster", operation_id = "getClusterHealth",
    responses((status = 200, body = ClusterHealth), Problems<403>))]
pub(crate) async fn health(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterHealth>, ApiError> {
    Ok(Json(health::read(cluster.as_ref(), (state.clock)()).await?))
}

/// The reads of `GET /cluster/capabilities` that decide whether the page opens: the first of the
/// cluster-wide reads that detecting the installed components makes.
fn capabilities_reads() -> Vec<Denied> {
    vec![list_read(
        "apiextensions.k8s.io",
        "customresourcedefinitions",
        None,
    )]
}

/// Whether the person may open Components: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/cluster/capabilities", tag = "cluster",
    operation_id = "checkCapabilities", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn capabilities_head(Person(cluster): Person) -> axum::http::StatusCode {
    crate::head::status(cluster.as_ref(), &capabilities_reads()).await
}

/// Which capabilities the cluster has, by Zeabur Catalog, with the version of each installed
/// component.
///
/// Detection reads cluster-wide objects (CRDs, ingress classes, workloads in every namespace) as
/// the person. If any of those reads is refused, the answer would show installed components as
/// missing, so the endpoint answers `403` instead: managing the cluster's components is for
/// people who can see the whole cluster, and the interface hides it for everyone else.
#[utoipa::path(get, path = "/api/v1/cluster/capabilities", tag = "cluster", operation_id = "listCapabilities",
    responses((status = 200, body = CapabilityList), Problems<403>))]
pub(crate) async fn capabilities(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<CapabilityList>, ApiError> {
    let read = zeabur_catalog_engine::facts::facts(&zeabur_catalog::cluster::PersonCluster::new(
        cluster.as_ref(),
    ))
    .await
    .map_err(|e| {
        let mut problem = zeabur_catalog::cluster::to_zeabur(e)
            .into_problem("the cluster's installed components");
        // The engine records refused list probes in unreadable. It also reads
        // the HelmChartConfig CRD directly to check support for spec.values.
        if problem.kind == Kind::Forbidden {
            problem.deny(crate::error::get_read(
                "apiextensions.k8s.io",
                "customresourcedefinitions",
                None,
                "helmchartconfigs.helm.cattle.io",
            ));
        }
        ApiError::from(problem)
    })?;
    let facts = &read.cluster;
    if let Some(refused) = facts.unreadable.first() {
        let mut problem = Problem {
            kubernetes: Some(zeabur_catalog::cluster::zeabur_status(
                refused.status.clone(),
            )),
            ..Problem::new(
                Kind::Forbidden,
                "Managing the cluster's components needs cluster administrator rights: Zeabur \
                 reads the whole cluster to see what is installed.",
            )
        };
        problem.deny(list_read_of_key(&refused.resource));
        return Err(ApiError::from(problem));
    }
    let current = catalog::current(&state).await;
    let mut capabilities = current.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
        zeabur_catalog::detect(snapshot, &current.components, facts)
    });
    capabilities.sort_by(|a, b| a.name.cmp(&b.name));
    let catalogue_commit = current
        .snapshot
        .as_ref()
        .map_or_else(String::new, |s| s.index.catalog.commit.clone());
    if let Some(snapshot) = current.snapshot {
        for component in capabilities.iter_mut().flat_map(|c| &mut c.components) {
            component.unsupported =
                zeabur_catalog_engine::install::unsupported_in(&snapshot, &component.id);
        }
        for installation in capabilities.iter_mut().flat_map(|c| &mut c.installations) {
            if installation.source == zeabur_catalog::InstallSource::Zeabur
                && let Some(file) = snapshot.components.get(&installation.component)
            {
                installation.unstarted =
                    zeabur_catalog_engine::installed::unstarted(&file.id, &file.declaration, facts);
                installation
                    .unstarted
                    .extend(components::inline_unstarted(cluster.as_ref(), file, &read).await?);
            }
            installation.outdated =
                components::zeaburs_outdated(cluster.as_ref(), installation).await?;
        }
    }
    Ok(Json(CapabilityList {
        catalogue_commit,
        items: capabilities,
    }))
}

fn resources(map: Option<&BTreeMap<String, Quantity>>) -> ResourceList {
    ResourceList(
        map.into_iter()
            .flatten()
            .map(|(name, q)| (name.clone(), q.0.clone()))
            .collect(),
    )
}

/// Roles from `node-role.kubernetes.io/<role>` label keys and the legacy `kubernetes.io/role`
/// value, as `kubectl get nodes` prints them [k8s-printers]; `master` is the old name of
/// `control-plane`.
///
/// [k8s-printers]: https://github.com/kubernetes/kubernetes/blob/master/pkg/printers/internalversion/printers.go
pub(crate) fn roles(labels: Option<&BTreeMap<String, String>>) -> Vec<String> {
    let mut roles: Vec<String> = labels
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            key.strip_prefix("node-role.kubernetes.io/")
                .filter(|r| !r.is_empty())
                .map(str::to_owned)
                .or_else(|| (key == "kubernetes.io/role").then(|| value.clone()))
        })
        .map(|r| {
            if r == "master" {
                "control-plane".to_owned()
            } else {
                r
            }
        })
        .collect();
    roles.sort();
    roles.dedup();
    roles
}

/// Whether `taint` keeps pods off a node because someone chose which may run there. The taints
/// Kubernetes sets for a condition or a cordon start with `node.kubernetes.io/`
/// (<https://kubernetes.io/docs/reference/labels-annotations-taints/>).
fn restricts(taint: &zeabur_kube::k8s_openapi::api::core::v1::Taint) -> bool {
    taint.effect != "PreferNoSchedule" && !taint.key.starts_with("node.kubernetes.io/")
}

/// A node, without the pods' sums.
fn node_view(node: &Node) -> NodeView {
    let name = node.metadata.name.clone().unwrap_or_default();
    let status = node.status.as_ref();
    let conditions = status.and_then(|s| s.conditions.as_ref());
    let generic = GenericStatus {
        observed_generation: None,
        conditions: conditions
            .into_iter()
            .flatten()
            .map(|c| Condition {
                type_: c.type_.clone(),
                status: c.status.clone(),
                reason: c.reason.clone(),
                message: c.message.clone(),
                last_transition_time: c.last_transition_time.as_ref().map(|t| t.0),
            })
            .collect(),
    };
    let readiness = readiness::generic(&node.metadata, &generic).readiness;
    let info = status.and_then(|s| s.node_info.as_ref());
    let field = |pick: fn(&zeabur_kube::k8s_openapi::api::core::v1::NodeSystemInfo) -> &String| {
        info.map_or_default(|i| pick(i).clone())
    };
    let capacity_map = status.and_then(|s| s.capacity.as_ref());
    let allocatable_map = status.and_then(|s| s.allocatable.as_ref()).or(capacity_map);
    let spec = node.spec.as_ref();
    NodeView {
        id: format!("cluster/nodes/{name}"),
        origin: ObjectReference::complete("v1", "Node", None, &name),
        name,
        roles: roles(node.metadata.labels.as_ref()),
        readiness,
        conditions: generic.conditions,
        cordoned: spec.and_then(|s| s.unschedulable).unwrap_or(false),
        taints: spec
            .and_then(|s| s.taints.as_ref())
            .into_iter()
            .flatten()
            .map(|t| Taint {
                key: t.key.clone(),
                value: t.value.clone().filter(|v| !v.is_empty()),
                effect: t.effect.clone(),
            })
            .collect(),
        restricted: spec
            .and_then(|s| s.taints.as_ref())
            .is_some_and(|taints| taints.iter().any(restricts)),
        internal_ip: status
            .and_then(|s| s.addresses.as_ref())
            .and_then(|a| a.iter().find(|a| a.type_ == "InternalIP"))
            .map(|a| a.address.clone()),
        kubelet_version: field(|i| &i.kubelet_version),
        os_image: field(|i| &i.os_image),
        kernel_version: field(|i| &i.kernel_version),
        architecture: field(|i| &i.architecture),
        container_runtime: field(|i| &i.container_runtime_version),
        allocatable: resources(allocatable_map),
        capacity: resources(capacity_map),
        requests: None,
        limits: None,
        movable_pods: None,
        leaving_pods: None,
        pinned_pods: None,
        usage: None,
        memory: None,
        disk: None,
        created_at: node.metadata.creation_timestamp.as_ref().map(|t| t.0),
        issues: Vec::new(),
    }
}

/// CPU, memory and pods of both lists added up.
fn plus(a: Option<ResourceList>, b: Option<ResourceList>) -> Option<ResourceList> {
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (x, None) => return x,
        (None, y) => return y,
    };
    let add = |read: fn(&ResourceList) -> Option<u64>| match (read(&a), read(&b)) {
        (Some(x), Some(y)) => Some(x.saturating_add(y)),
        (x, None) => x,
        (None, y) => y,
    };
    let sum = ResourceList::amounts(
        add(ResourceList::cpu_millicores).unwrap_or(0),
        add(ResourceList::memory_bytes).unwrap_or(0),
    );
    Some(match add(ResourceList::pods) {
        Some(pods) => sum.with_pods(pods),
        None => sum,
    })
}

const fn disk_plus(a: Option<DiskUsage>, b: Option<DiskUsage>) -> Option<DiskUsage> {
    match (a, b) {
        (Some(a), Some(b)) => Some(DiskUsage {
            capacity_bytes: a.capacity_bytes.saturating_add(b.capacity_bytes),
            used_bytes: a.used_bytes.saturating_add(b.used_bytes),
            available_bytes: a.available_bytes.saturating_add(b.available_bytes),
        }),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Each node's usage from metrics-server's quantities.
fn usage_by_node(usage: Vec<(String, String, String)>) -> BTreeMap<String, ResourceList> {
    usage
        .into_iter()
        .map(|(node, cpu, memory)| {
            (
                node,
                ResourceList::amounts(
                    capacity::millicores(&cpu).unwrap_or(0),
                    capacity::bytes(&memory).unwrap_or(0),
                ),
            )
        })
        .collect()
}

/// metrics-server's node metrics, through its module.
async fn node_metrics(cluster: &dyn zeabur_kube::Cluster) -> Result<Reading<Status>, ClusterError> {
    modules::read_metrics(cluster, &zeabur_modules::metrics_server::NODE_METRICS, None).await
}

/// Each node's usage as `(node, cpu, memory)` quantities.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers objects of any kind"
)]
fn node_usage(objects: &[DynamicObject]) -> Result<Vec<(String, String, String)>, ClusterError> {
    Ok(
        zeabur_modules::metrics_server::node_usage(&zeabur_modules::try_parsed_all(objects)?)
            .into_iter()
            .map(|u| (u.node, u.cpu, u.memory))
            .collect(),
    )
}

/// Each node's pod memory for the split, when pods, their metrics and the namespaces were all
/// read. A refusal of the pods' metrics or of namespaces goes into `unreadable`.
fn pod_memory(
    pods: Option<&zeabur_kube::ClusterPods>,
    metrics: Result<Reading<Status>, ClusterError>,
    namespaces: Result<Vec<zeabur_kube::k8s_openapi::api::core::v1::Namespace>, ClusterError>,
    unreadable: &mut Vec<Status>,
) -> Result<Option<BTreeMap<String, memory_split::PodMemory>>, ApiError> {
    let namespaces = optional(namespaces, list_read("", "namespaces", None), unreadable)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's namespaces")))?;
    let samples = match metrics {
        Ok(Reading::Objects(objects)) => zeabur_modules::try_parsed_all(&objects)
            .ok()
            .map(|parsed| zeabur_modules::metrics_server::pod_usage(&parsed)),
        Ok(Reading::Refused(refusal)) => {
            unreadable.push(refusal);
            None
        }
        Ok(Reading::NotInstalled(_)) | Err(_) => None,
    };
    let (Some(pods), Some(samples), Some(namespaces)) = (pods, samples, namespaces) else {
        return Ok(None);
    };
    let projects: BTreeSet<String> = namespaces
        .into_iter()
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|l| l.contains_key(zeabur_core::names::LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name)
        .collect();
    Ok(Some(memory_split::by_node(&pods.pods, &samples, &projects)))
}

/// The read of `GET /cluster/nodes` that decides whether the Cluster overview opens.
fn nodes_reads() -> Vec<Denied> {
    vec![list_read("", "nodes", None)]
}

/// Whether the person may open the Cluster overview: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/cluster/nodes", tag = "cluster",
    operation_id = "checkClusterNodes", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn nodes_head(Person(cluster): Person) -> axum::http::StatusCode {
    crate::head::status(cluster.as_ref(), &nodes_reads()).await
}

/// The nodes: roles, health, versions, and what their pods request against what is allocatable.
///
/// Requests and limits are summed per node from every unfinished pod, the way `kubectl describe
/// node` sums them (see `capacity`); usage is added only when metrics-server is installed and
/// readable, and is approximate ("meant only for autoscaling purposes"
/// [metrics-server]). With the pods' metrics and the namespaces too, each node's memory is split
/// into the system, Zeabur's components, the services and what is free (see `memory_split`). Each
/// node's disk comes from the metrics store (see `disks`), and `disk` says when it could not. `403`
/// when nodes cannot be listed; a refusal of pods, metrics or the store leaves those parts out and
/// says so.
///
/// [metrics-server]: https://github.com/kubernetes-sigs/metrics-server
#[utoipa::path(get, path = "/api/v1/cluster/nodes", tag = "cluster", operation_id = "listNodes",
    responses((status = 200, body = NodeList), Problems<403>))]
pub(crate) async fn nodes(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<NodeList>, ApiError> {
    Ok(Json(node_list(&state, cluster.as_ref()).await?))
}

/// What [`nodes`] answers.
pub(crate) async fn node_list(
    state: &AppState,
    cluster: &dyn zeabur_kube::Cluster,
) -> Result<NodeList, ApiError> {
    let (nodes, pods, usage, pod_usage, namespaces, asked) = futures_util::join!(
        cluster.list::<Node>(None),
        cluster.cluster_pods(WIDE_LIMIT),
        node_metrics(cluster),
        modules::read_metrics(cluster, &zeabur_modules::metrics_server::POD_METRICS, None),
        cluster.namespaces(),
        disks::ask(cluster, state, disks::NODE_FILESYSTEMS)
    );
    let nodes = nodes.map_err(|e| {
        refused(
            e,
            "the cluster's nodes",
            "`list` on `nodes` (cluster-wide)",
            list_read("", "nodes", None),
        )
    })?;
    let mut unreadable = Vec::new();
    let pods = optional(pods, list_read("", "pods", None), &mut unreadable)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's pods")))?;
    let (usage, usage_error) = match modules::measured(usage, node_usage) {
        Ok(usage) => (usage_by_node(usage), None),
        Err(error) => (BTreeMap::new(), Some(error)),
    };

    let movable = movable_pods(cluster, &nodes, pods.as_ref(), &mut unreadable).await?;
    let mut sums: BTreeMap<String, (Amount, Amount, u64)> = BTreeMap::new();
    if let Some(pods) = &pods {
        for pod in &pods.pods {
            let Some(node) = &pod.node_name else {
                continue;
            };
            let (requests, limits) = capacity::pod_amounts(pod);
            let entry = sums.entry(node.clone()).or_default();
            entry.0.add(requests);
            entry.1.add(limits);
            entry.2 += 1;
        }
    }
    let pod_memory = pod_memory(pods.as_ref(), pod_usage, namespaces, &mut unreadable)?;

    let mut items: Vec<NodeView> = nodes.iter().map(node_view).collect();
    let (disks, disk_error) = match asked.samples {
        Ok(samples) => (disks::node_disks(&samples, &nodes), None),
        Err(error) => (BTreeMap::new(), Some(error)),
    };
    unreadable.extend(asked.errors);
    let mut totals = NodeTotals::default();
    for item in &mut items {
        item.disk = disks.get(&item.name).copied();
        totals.disk = disk_plus(totals.disk, item.disk);
        if pods.is_some() {
            let (requests, limits, count) = sums.get(&item.name).copied().unwrap_or_default();
            item.requests =
                Some(ResourceList::amounts(requests.cpu, requests.memory).with_pods(count));
            item.limits = Some(ResourceList::amounts(limits.cpu, limits.memory));
            if let Some(movable) = &movable {
                let counts = movable.get(&item.name).copied().unwrap_or_default();
                item.movable_pods = Some(counts.moving);
                item.leaving_pods = Some(counts.leaving);
                item.pinned_pods = Some(counts.pinned);
            }
        }
        item.usage = usage.get(&item.name).cloned();
        item.memory = memory_split::of(item, pod_memory.as_ref());
        totals.allocatable =
            plus(Some(totals.allocatable), Some(item.allocatable.clone())).unwrap_or_default();
        totals.capacity =
            plus(Some(totals.capacity), Some(item.capacity.clone())).unwrap_or_default();
        totals.requests = plus(totals.requests, item.requests.clone());
        totals.limits = plus(totals.limits, item.limits.clone());
        totals.usage = plus(totals.usage, item.usage.clone());
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    let judged = node_health::judge(&mut items);
    let pod_scan = PodScan::of(pods.as_ref());
    let pods_scanned = pods.as_ref().map_or(0, |p| p.pods.len());
    Ok(NodeList {
        totals,
        pod_scan,
        pods_scanned,
        usage_error,
        disk_error,
        errors: unreadable,
        thresholds: node_health::THRESHOLDS,
        attention: judged.attention,
        worst_first: judged.worst_first,
        worst: judged.worst,
        items,
    })
}

/// Each node's pods as maintenance sees them, when the pods were listed; a refused
/// PersistentVolume list goes into `unreadable`.
async fn movable_pods(
    cluster: &dyn zeabur_kube::Cluster,
    nodes: &[Node],
    pods: Option<&zeabur_kube::ClusterPods>,
    unreadable: &mut Vec<Status>,
) -> Result<Option<BTreeMap<String, maintenance::NodePods>>, ApiError> {
    let Some(pods) = pods else {
        return Ok(None);
    };
    optional(
        maintenance::node_pods(cluster, nodes, &pods.pods).await,
        list_read("", "persistentvolumes", None),
        unreadable,
    )
    .map_err(|e| ApiError::from(e.into_problem("the cluster's PersistentVolumes")))
}

/// The cluster's version and what it calls for: end of life from the bundled table, version
/// skew between kube-apiserver and the kubelets, and newer patches and minors from
/// system-upgrade-controller's Plans.
///
/// Zeabur makes no outbound request: without Plans, newer versions are not reported (see
/// [`zeabur_catalog::versions`]). Readable by everyone signed in; nodes and Plans the person
/// may not list are named in `unreadable`, so the interface can say which permission is missing.
#[utoipa::path(get, path = "/api/v1/cluster/upgrades", tag = "cluster", operation_id = "getUpgrades",
    responses((status = 200, body = Upgrades), Problems<401>))]
pub(crate) async fn upgrades(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<Upgrades>, ApiError> {
    let (version, nodes, plans) = futures_util::join!(
        cluster.version(),
        cluster.list::<Node>(None),
        upgrade_plans(cluster.as_ref())
    );
    let version = version.map_err(|e| ApiError::from(e.into_problem("the cluster's version")))?;
    let mut unreadable = Vec::new();
    let nodes = optional(nodes, list_read("", "nodes", None), &mut unreadable)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's nodes")))?
        .unwrap_or_default();
    // Plans refused: `unreadable` names the missing permission. Not installed (no CRD): none.
    let statuses =
        match plans.map_err(|e| ApiError::from(e.into_problem("the cluster's upgrade plans")))? {
            Reading::Objects(objects) => plan_statuses(&objects, &mut unreadable),
            Reading::NotInstalled(_) => Vec::new(),
            Reading::Refused(refusal) => {
                unreadable.push(refusal);
                Vec::new()
            }
        };
    let kubelets: Vec<(String, String)> = nodes
        .iter()
        .filter_map(|n| {
            Some((
                n.metadata.name.clone()?,
                n.status
                    .as_ref()?
                    .node_info
                    .as_ref()?
                    .kubelet_version
                    .clone(),
            ))
        })
        .collect();
    let today = (state.clock)().to_zoned(TimeZone::UTC).date();
    let assessment = versions::assess(&Inputs {
        current: &version,
        today,
        kubelets: &kubelets,
        plans: &statuses,
    });
    let badge = versions::findings(&assessment.states).next();
    let attention = versions::findings(&assessment.states)
        .filter(|f| matches!(f.health, Health::Fail | Health::Warn))
        .collect();
    Ok(Json(Upgrades {
        id: "cluster/upgrades".to_owned(),
        distribution: distribution(&version),
        kubernetes_version: version,
        minor: assessment.minor,
        release: assessment.release,
        data_copied_on: versions::DATA_AS_OF,
        badge,
        attention,
        states: assessment.states,
        patch: assessment.patch,
        next_minor: assessment.next_minor,
        skew: assessment.skew,
        upgrading: assessment.upgrading,
        errors: unreadable,
    }))
}

/// system-upgrade-controller's Plans, through its module.
async fn upgrade_plans(
    cluster: &dyn zeabur_kube::Cluster,
) -> Result<Reading<Status>, ClusterError> {
    modules::read(cluster, &zeabur_modules::system_upgrade_controller::PLANS).await
}

/// The Plans as the version assessment reads them. Why a Plan does not read goes into `unreadable`.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers objects of any kind"
)]
fn plan_statuses(objects: &[DynamicObject], unreadable: &mut Vec<Status>) -> Vec<PlanStatus> {
    let (read, unread): (Vec<_>, Vec<_>) =
        zeabur_modules::system_upgrade_controller::plans(objects)
            .into_iter()
            .partition(|p| p.errors.is_empty());
    unreadable.extend(unread.into_iter().flat_map(|p| p.errors));
    read.into_iter()
        .map(|p| PlanStatus {
            latest_version: p.latest_version,
            applying: p.applying,
        })
        .collect()
}

/// The parameters of the cluster's events (for the description; parsed by [`EventQuery`]).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, utoipa::IntoParams)]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub(crate) struct ClusterEventParams {
    /// Only events of this type: `Normal` or `Warning` (any case).
    r#type: Option<String>,
    /// Only events that last happened within this many seconds.
    since_seconds: Option<i64>,
    /// Only events about objects in this namespace.
    namespace: Option<String>,
    /// Only events about objects of this kind (`Pod`, `Node`; any case).
    kind: Option<String>,
    /// Only events with this reason (`BackOff`; any case).
    reason: Option<String>,
    /// Only events with this text in the object's kind or name, the reason or the note (any
    /// case).
    text: Option<String>,
}

/// What a list of the cluster's events keeps, besides their type.
struct ClusterEventFilter {
    /// Unix seconds; events last seen before it are left out.
    cutoff: Option<i64>,
    namespace: Option<String>,
    kind: Option<String>,
    reason: Option<String>,
    /// In lower case.
    text: Option<String>,
}

impl ClusterEventFilter {
    fn keeps(&self, event: &Event) -> bool {
        let regarding = event.regarding.as_ref();
        let kind = regarding.and_then(|r| r.kind.as_deref());
        let name = regarding.and_then(|r| r.name.as_deref());
        let reason = event.reason.as_deref();
        let same = |wanted: Option<&String>, value: Option<&str>| {
            wanted.is_none_or(|w| value.is_some_and(|v| v.eq_ignore_ascii_case(w)))
        };
        self.cutoff
            .is_none_or(|cutoff| last_seen(event).is_some_and(|t| t.as_second() >= cutoff))
            && same(
                self.namespace.as_ref(),
                regarding.and_then(|r| r.namespace.as_deref()),
            )
            && same(self.kind.as_ref(), kind)
            && same(self.reason.as_ref(), reason)
            && self.text.as_ref().is_none_or(|text| {
                [kind, name, reason, event.note.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|part| part.to_lowercase().contains(text))
            })
    }
}

/// The workload of each pod and of each `ReplicaSet` with a pod, by namespace, kind and name.
type Workloads = BTreeMap<(String, &'static str, String), PodWorkload>;

fn workloads_of(pods: Vec<ClusterPod>) -> Workloads {
    pods.into_iter()
        .filter_map(|pod| Some((pod.namespace, pod.name, pod.workload?)))
        .flat_map(|(namespace, name, workload)| {
            let replica_set = workload.replica_set.clone().map(|replica_set| {
                (
                    (namespace.clone(), "ReplicaSet", replica_set),
                    workload.clone(),
                )
            });
            [Some(((namespace, "Pod", name), workload)), replica_set]
        })
        .flatten()
        .collect()
}

/// The service an event is about: the workload itself, or the one its pod or `ReplicaSet` runs
/// for. `None` for any other object, and for one whose pods are gone or may not be read.
fn service_of(event: &Event, workloads: &Workloads) -> Option<ObjectReference> {
    let regarding = event.regarding.as_ref()?;
    let namespace = regarding
        .namespace
        .as_deref()
        .or(event.metadata.namespace.as_deref())?;
    let name = regarding.name.as_deref()?;
    let owned = |kind| {
        let workload = workloads.get(&(namespace.to_owned(), kind, name.to_owned()))?;
        Some((workload.kind.as_str(), workload.name.as_str()))
    };
    let (kind, name) = match regarding.kind.as_deref()? {
        "Pod" => owned("Pod")?,
        "ReplicaSet" => owned("ReplicaSet")?,
        kind => (kind, name),
    };
    workload_reference(kind, namespace, name)
}

/// The workload as a service with a page of its own; `None` for any other kind.
fn workload_reference(kind: &str, namespace: &str, name: &str) -> Option<ObjectReference> {
    let api_version = match kind {
        "Deployment" | "StatefulSet" | "DaemonSet" => "apps/v1",
        "Job" | "CronJob" => "batch/v1",
        _ => return None,
    };
    Some(ObjectReference::complete(
        api_version,
        kind,
        Some(namespace),
        name,
    ))
}

/// The read of `GET /cluster/events` that decides whether the page opens.
fn events_reads() -> Vec<Denied> {
    vec![list_read("events.k8s.io", "events", None)]
}

/// Whether the person may open the cluster's events: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/cluster/events", tag = "cluster",
    operation_id = "checkClusterEvents", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn events_head(Person(cluster): Person) -> axum::http::StatusCode {
    crate::head::status(cluster.as_ref(), &events_reads()).await
}

/// Events of every namespace, the newest `limit` of them (100 by default), for finding a cause:
/// every event Kubernetes still holds, those of a pod's start-up included.
///
/// The filters apply before `limit`, so a filtered list reaches further back. `namespaces`,
/// `kinds` and `reasons` say what the events of the type asked for can be filtered by.
///
/// At most 5,000 events are read (`partial` says when there were more); `totalSize` counts every
/// event read that matched, also those past the limit.
#[utoipa::path(get, path = "/api/v1/cluster/events", tag = "cluster", operation_id = "listClusterEvents",
    params(ClusterEventParams, LimitParams),
    responses((status = 200, body = ClusterEventList), Problems<400>,
              Problems<403>))]
pub(crate) async fn events(
    State(state): State<AppState>,
    Person(cluster): Person,
    RawQuery(query): RawQuery,
) -> Result<Json<ClusterEventList>, ApiError> {
    let mut query = EventQuery::parse(
        query.as_deref(),
        &[
            "type",
            "sinceSeconds",
            "namespace",
            "kind",
            "reason",
            "text",
        ],
    )?;
    let since = match query.filters.get("sinceSeconds") {
        None => None,
        Some(text) => Some(text.parse::<i64>().ok().filter(|&s| s > 0).ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                format!("`sinceSeconds` must be a positive whole number, not {text:?}."),
            ))
        })?),
    };
    let event_type = query.filters.remove("type");
    let filter = ClusterEventFilter {
        cutoff: since.map(|s| (state.clock)().as_second().saturating_sub(s)),
        namespace: query.filters.remove("namespace"),
        kind: query.filters.remove("kind"),
        reason: query.filters.remove("reason"),
        text: query.filters.remove("text").map(|t| t.to_lowercase()),
    };
    let (read, pods) = futures_util::join!(
        cluster.cluster_events(WIDE_LIMIT),
        cluster.cluster_pods(WIDE_LIMIT),
    );
    let read = read.map_err(|e| {
        refused(
            e,
            "the cluster's events",
            "`list` on `events` in the `events.k8s.io` group (cluster-wide)",
            list_read("events.k8s.io", "events", None),
        )
    })?;
    // Without the pods, their events name no service.
    let workloads = workloads_of(pods.map_or_else(|_| Vec::new(), |read| read.pods));
    let of_type: Vec<&Event> = read
        .events
        .iter()
        .filter(|e| {
            event_type.as_ref().is_none_or(|wanted| {
                e.type_
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(wanted))
            })
        })
        .collect();
    let distinct = |value: fn(&Event) -> Option<&String>| -> Vec<String> {
        of_type
            .iter()
            .filter_map(|e| value(e))
            .filter(|v| !v.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect()
    };
    let mut matched: Vec<(EventKey, &Event)> = of_type
        .iter()
        .filter(|e| filter.keeps(e))
        .map(|&e| {
            let namespace = e.metadata.namespace.as_deref().unwrap_or_default();
            let (time, name) = event_key(e);
            ((time, format!("{namespace}/{name}")), e)
        })
        .collect();
    matched.sort_by(|a, b| newest_first(&a.0, &b.0));
    Ok(Json(ClusterEventList {
        total_size: matched.len(),
        items: matched
            .into_iter()
            .take(query.limit)
            .map(|(_, e)| ClusterEventView {
                event: event_view(e.metadata.namespace.as_deref().unwrap_or_default(), e),
                service: service_of(e, &workloads),
            })
            .collect(),
        namespaces: distinct(|e| e.regarding.as_ref()?.namespace.as_ref()),
        kinds: distinct(|e| e.regarding.as_ref()?.kind.as_ref()),
        reasons: distinct(|e| e.reason.as_ref()),
        partial: read.truncated,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_come_from_labels_and_master_is_control_plane() {
        let labels = BTreeMap::from([
            (
                "node-role.kubernetes.io/master".to_owned(),
                "true".to_owned(),
            ),
            ("node-role.kubernetes.io/etcd".to_owned(), "true".to_owned()),
            (
                "node-role.kubernetes.io/control-plane".to_owned(),
                String::new(),
            ),
            ("kubernetes.io/hostname".to_owned(), "a".to_owned()),
        ]);
        assert_eq!(roles(Some(&labels)), ["control-plane", "etcd"]);
        assert_eq!(roles(None), Vec::<String>::new());
    }

    #[test]
    fn a_nodes_readiness_follows_its_ready_condition_and_its_conditions_are_sent_as_written() {
        use zeabur_model::readiness::{Reason, Status};
        let cases = [
            (
                serde_json::json!([{"type": "Ready", "status": "True", "reason": "KubeletReady"}]),
                (Status::Current, Reason::Ready),
            ),
            (
                serde_json::json!([{"type": "Ready", "status": "Unknown", "reason": "NodeStatusUnknown",
                    "message": "Kubelet stopped posting node status."}]),
                (Status::InProgress, Reason::NotReady),
            ),
            (
                serde_json::json!(null),
                (Status::Current, Reason::NoReadyCondition),
            ),
        ];
        for (conditions, readiness) in cases {
            let node: Node = serde_json::from_value(serde_json::json!({
                "metadata": {"name": "a"}, "status": {"conditions": conditions}
            }))
            .unwrap();
            let view = node_view(&node);
            assert_eq!((view.readiness.status, view.readiness.reason), readiness);
            let written: Vec<Condition> = serde_json::from_value(conditions).unwrap_or_default();
            assert_eq!(view.conditions, written);
        }
    }

    #[test]
    fn the_version_names_the_distribution() {
        assert_eq!(distribution("v1.36.5+k3s1").as_deref(), Some("k3s"));
        assert_eq!(distribution("v1.36.5+rke2r1").as_deref(), Some("rke2"));
        assert_eq!(
            distribution("v1.35.7+kubesolo-v1.2.3").as_deref(),
            Some("kubesolo")
        );
        assert_eq!(distribution("v1.36.2"), None);
    }
}
