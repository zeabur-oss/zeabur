//! The services with a replica on one node.
//!
//! Project workloads are limited to the projects the person may open.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::isolation::PLATFORM_LABEL;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Denied, Status};
use zeabur_core::quantity;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, ClusterPod, ContainerResources};
use zeabur_model::kernel::object::api_group;
use zeabur_model::{
    DataStore, LocalObjectRef, ObjectReference, Replicas, ResourceList, ServiceRole, WorkloadKind,
    WorkloadRef,
};
use zeabur_modules::metrics_server::PodUsage;

use super::{WIDE_LIMIT, modules, optional, workload_reference};
use crate::error::{ApiError, Problems, list_read};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::problems::{CONCURRENCY, read_projects};
use crate::projects::ProjectRead;
use crate::views::PodScan;

/// What pods run for: the workload that controls them, or a pod nothing controls.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeWorkload {
    /// The namespace.
    pub namespace: String,
    /// `Deployment`, `StatefulSet`, the kind of an operator's resource, or `Pod`.
    pub kind: String,
    /// The name.
    pub name: String,
    /// The API group of `kind`; never sent.
    #[serde(skip)]
    pub group: String,
}

impl NodeWorkload {
    pub(super) fn of(pod: &ClusterPod) -> Self {
        let object = pod.workload.as_ref().map_or_else(
            || LocalObjectRef::of::<Pod>(&pod.name),
            |workload| workload.object.clone(),
        );
        Self::new(&pod.namespace, object)
    }

    pub(super) fn new(namespace: &str, object: LocalObjectRef) -> Self {
        let LocalObjectRef { group, kind, name } = object;
        Self {
            namespace: namespace.to_owned(),
            group,
            kind,
            name,
        }
    }
}

const fn near_limit_percent() -> u8 {
    90
}

/// What the service menu needs from its project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeServiceActions {
    /// The service's resource name.
    pub id: String,
    /// Its project.
    pub namespace: String,
    /// Its kind.
    pub kind: WorkloadKind,
    /// Its name.
    pub name: String,
    /// When the workload was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// The service icon.
    pub role: ServiceRole,
    /// The data store it runs, which decides the icon too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_store: Option<DataStore>,
    /// Ready and desired replicas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<Replicas>,
    /// The person may read logs.
    pub can_read_logs: bool,
    /// The person may change services.
    pub can_change: bool,
    /// A replica runs on another node. Unknown for an incomplete scan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<bool>,
}

/// A service with a replica on the node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeService {
    /// What runs.
    pub workload: NodeWorkload,
    /// The service with a page of its own; absent for an operator's resource and a single pod.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<ObjectReference>,
    /// Its namespace is a project. `false` for what the cluster itself needs.
    pub project: bool,
    /// Part of the cluster rather than a project.
    pub component: bool,
    /// A replica here is near its memory limit.
    pub near_limit: bool,
    /// Only for a service the person can open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<NodeServiceActions>,
    /// Its replicas on this node.
    pub replicas: u64,
    /// Its replicas on every node.
    pub total: u64,
    /// Usage on this node. A column is present only when every replica was measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ResourceList>,
}

/// The services on a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeServices {
    /// `cluster/nodes/<node>/services`.
    pub id: String,
    /// Percentage of a replica's memory limit at which to warn.
    #[schema(default = near_limit_percent)]
    pub near_limit_percent: u8,
    /// Projects first, then what uses the most memory.
    pub items: Vec<NodeService>,
    /// `unreadable` when the person may not list pods in all namespaces: `items` then has only
    /// the projects they may open.
    pub pod_scan: PodScan,
    /// The node's usage read alongside its replicas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_usage: Option<ResourceList>,
    /// Why nothing has `usage`: `404` when metrics-server is not installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_error: Option<Status>,
    /// What else could not be read, such as a project whose services are then missing here.
    pub errors: Vec<Status>,
}

#[derive(Default)]
struct Count {
    replicas: u64,
    total: u64,
    cpu: Option<u64>,
    memory: Option<u64>,
    near_limit: bool,
    elsewhere: bool,
    measured: u64,
}

fn unfinished(pod: &ClusterPod) -> bool {
    !pod.terminating && !matches!(pod.phase.as_deref(), Some("Succeeded" | "Failed"))
}

/// The workloads with an unfinished pod on `node`, with their replicas there and everywhere.
fn count(node: &str, pods: &[ClusterPod]) -> BTreeMap<NodeWorkload, Count> {
    let mut counts: BTreeMap<NodeWorkload, Count> = BTreeMap::new();
    for pod in pods.iter().filter(|p| unfinished(p)) {
        let count = counts.entry(NodeWorkload::of(pod)).or_default();
        count.total += 1;
        count.elsewhere |= pod.node_name.as_deref().is_some_and(|n| n != node);
        count.replicas += u64::from(pod.node_name.as_deref() == Some(node));
    }
    counts.retain(|_, count| count.replicas > 0);
    counts
}

fn running_containers(pod: &ClusterPod) -> impl Iterator<Item = &ContainerResources> {
    pod.containers
        .iter()
        .chain(pod.init_containers.iter().filter(|c| c.sidecar))
}

fn memory_limit(pod: &ClusterPod) -> Option<u64> {
    if let Some(limit) = pod
        .pod_resources
        .as_ref()
        .and_then(|r| r.limits.get("memory"))
    {
        return quantity::bytes(limit);
    }
    running_containers(pod).try_fold(0_u64, |sum, c| {
        sum.checked_add(quantity::bytes(c.limits.get("memory")?)?)
    })
}

impl Count {
    fn record(&mut self, sample: &PodUsage, pod: &ClusterPod) {
        if pod.containers.is_empty() {
            return;
        }
        let mut cpu = Some(0_u64);
        let mut memory = Some(0_u64);
        for container in running_containers(pod) {
            let Some(reading) = sample.containers.iter().find(|c| c.name == container.name) else {
                return;
            };
            cpu = cpu.and_then(|sum| sum.checked_add(quantity::millicores(&reading.cpu)?));
            memory = memory.and_then(|sum| sum.checked_add(quantity::bytes(&reading.memory)?));
        }
        self.near_limit |= memory.zip(memory_limit(pod)).is_some_and(|(used, limit)| {
            limit > 0
                && u128::from(used) * 100 >= u128::from(limit) * u128::from(near_limit_percent())
        });
        let add = |before: Option<u64>, value: Option<u64>| {
            if self.measured == 0 {
                value
            } else {
                before?.checked_add(value?)
            }
        };
        self.cpu = add(self.cpu, cpu);
        self.memory = add(self.memory, memory);
        self.measured += 1;
    }

    fn usage(&self) -> Option<ResourceList> {
        (self.measured == self.replicas).then(|| {
            ResourceList::written(
                self.cpu.map(quantity::of_millicores),
                self.memory.map(quantity::of_bytes),
            )
            .with_pods(self.measured)
        })
    }
}

/// Adds what the pods on the node use to their workloads, from one read of metrics-server, or one
/// per namespace when the person may not read all of them.
async fn measure(
    cluster: &dyn Cluster,
    node: &str,
    pods: &[ClusterPod],
    everywhere: bool,
    counts: &mut BTreeMap<NodeWorkload, Count>,
) -> Option<Status> {
    let here: BTreeMap<_, _> = pods
        .iter()
        .filter(|p| unfinished(p) && p.node_name.as_deref() == Some(node))
        .map(|p| ((p.namespace.as_str(), p.name.as_str()), p))
        .collect();
    let scopes: BTreeSet<_> = if everywhere {
        BTreeSet::from([None])
    } else {
        here.keys()
            .map(|(namespace, _)| Some((*namespace).to_owned()))
            .collect()
    };
    let reads: Vec<_> = futures_util::stream::iter(scopes)
        .map(|scope| async move {
            modules::read_metrics(
                cluster,
                &zeabur_modules::metrics_server::POD_METRICS,
                scope.as_deref(),
            )
            .await
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    let mut refusal = None;
    for read in reads {
        let samples = modules::measured(read, |objects| {
            Ok(zeabur_modules::metrics_server::pod_usage(
                &zeabur_modules::try_parsed_all(objects)?,
            ))
        });
        match samples {
            Ok(samples) => {
                for sample in samples {
                    let Some(pod) = here.get(&(sample.namespace.as_str(), sample.pod.as_str()))
                    else {
                        continue;
                    };
                    if let Some(count) = counts.get_mut(&NodeWorkload::of(pod)) {
                        count.record(&sample, pod);
                    }
                }
            }
            Err(error) => refusal = Some(error),
        }
    }
    refusal
}

/// Check rights once per project.
async fn actions(
    cluster: &dyn Cluster,
    reads: Vec<Arc<ProjectRead>>,
    scan: PodScan,
    counts: &BTreeMap<NodeWorkload, Count>,
) -> BTreeMap<NodeWorkload, NodeServiceActions> {
    let mut projects = futures_util::stream::iter(reads)
        .map(|read| async move {
            let project = &read.document.project;
            let logs = Denied::new("get", "", "pods/log", Some(&project.namespace), None);
            let (rules, allowed) = futures_util::join!(
                cluster.access_rules(&project.namespace),
                cluster.review_access(&logs)
            );
            (
                read,
                rules.ok().and_then(|r| r.read_only()) == Some(false),
                allowed.unwrap_or(false),
            )
        })
        .buffered(CONCURRENCY);
    let mut result = BTreeMap::new();
    while let Some((read, can_change, can_read_logs)) = projects.next().await {
        let project = &read.document.project;
        for service in &project.services {
            let w = &service.workload;
            let group = api_group(w.kind.api_version());
            let object = LocalObjectRef::new(group, w.kind.as_str(), &w.name);
            let key = NodeWorkload::new(&project.namespace, object);
            let Some(count) = counts.get(&key) else {
                continue;
            };
            result.insert(
                key,
                NodeServiceActions {
                    id: service.id.clone(),
                    namespace: project.namespace.clone(),
                    kind: w.kind,
                    name: w.name.clone(),
                    created_at: w.created_at,
                    role: service.role,
                    data_store: service.data_store,
                    replicas: w.replicas,
                    can_change,
                    can_read_logs,
                    elsewhere: (scan == PodScan::Complete).then_some(count.elsewhere),
                },
            );
        }
    }
    result
}

fn places(state: &AppState, namespaces: &[Namespace]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut projects = BTreeSet::new();
    let mut components = BTreeSet::new();
    for n in namespaces {
        let Some(name) = &n.metadata.name else {
            continue;
        };
        let labelled = |key: &str| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|l| l.contains_key(key))
        };
        if labelled(LABEL_PROJECT) {
            projects.insert(name.clone());
        } else if labelled(PLATFORM_LABEL)
            || crate::projects::namespace::holds_components(&state.settings, &n.metadata)
        {
            components.insert(name.clone());
        }
    }
    (projects, components)
}

fn relevant(
    namespaces: Vec<Namespace>,
    wide: Option<&zeabur_kube::ClusterPods>,
    node: &str,
) -> Vec<Namespace> {
    let Some(wide) = wide else { return namespaces };
    let present: BTreeSet<_> = wide
        .pods
        .iter()
        .filter(|p| p.node_name.as_deref() == Some(node))
        .map(|p| p.namespace.as_str())
        .collect();
    namespaces
        .into_iter()
        .filter(|n| {
            n.metadata
                .name
                .as_deref()
                .is_some_and(|name| present.contains(name))
        })
        .collect()
}

/// The services with a replica on this node, with how many of their replicas are here and the
/// CPU and memory those use.
///
/// Reads at most 5,000 pods. Without `list` on pods in all namespaces, only the projects the
/// person may open are here and `podScan` is `unreadable`.
#[utoipa::path(get, path = "/api/v1/cluster/nodes/{node}/services", tag = "cluster",
    operation_id = "listNodeServices",
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = NodeServices), Problems<401>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(node): Path<String>,
) -> Result<Json<NodeServices>, ApiError> {
    let mut errors = Vec::new();
    let (pods, namespaces) = futures_util::join!(
        cluster.cluster_pods(WIDE_LIMIT),
        cluster.list::<Namespace>(None)
    );
    let namespaces = optional(namespaces, list_read("", "namespaces", None), &mut errors)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's namespaces")))?;
    let wide = optional(pods, list_read("", "pods", None), &mut errors)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's pods")))?
        // Without namespace labels only the project reads can confirm a pod belongs here.
        .filter(|_| namespaces.is_some());
    let namespaces = namespaces.unwrap_or_default();
    let mut pod_scan = PodScan::of(wide.as_ref());
    let everywhere = wide.is_some();
    let (projects, components) = places(&state, &namespaces);
    let reads = read_projects(&state, &cluster, relevant(namespaces, wide.as_ref(), &node)).await;
    errors.extend(reads.errors);
    errors.extend(
        reads
            .read
            .iter()
            .filter_map(|r| r.document.unread("pods").cloned()),
    );
    let pods = match wide {
        Some(wide) => wide.pods,
        None => reads
            .read
            .iter()
            .flat_map(|r| &r.snapshot.pods)
            .map(ClusterPod::of)
            .collect::<Result<_, _>>()
            .map_err(|e| ApiError::from(e.into_problem("the pods of your projects")))?,
    };

    let readable: BTreeSet<_> = reads
        .read
        .iter()
        .map(|read| read.document.project.namespace.as_str())
        .collect();
    let mut counts = count(&node, &pods);
    counts.retain(|workload, _| {
        if projects.contains(&workload.namespace) && !readable.contains(workload.namespace.as_str())
        {
            // A project that could not be read is in `errors`; one without its error is not theirs.
            let failed = |e: &Status| {
                e.details
                    .as_ref()
                    .is_some_and(|d| d.name == workload.namespace)
            };
            if !errors.iter().any(failed) {
                pod_scan = PodScan::Unreadable;
            }
            return false;
        }
        true
    });
    let mut actions = actions(cluster.as_ref(), reads.read, pod_scan, &counts).await;
    let (usage_error, metrics) = futures_util::join!(
        measure(cluster.as_ref(), &node, &pods, everywhere, &mut counts),
        super::node_metrics(cluster.as_ref())
    );
    let node_usage = modules::measured(metrics, super::node_usage)
        .ok()
        .and_then(|usage| super::usage_by_node(usage).remove(&node));
    let mut items: Vec<NodeService> = counts
        .into_iter()
        .map(|(workload, count)| {
            let project = projects.contains(&workload.namespace);
            NodeService {
                service: WorkloadKind::of(&workload.group, &workload.kind).map(|kind| {
                    let name = workload.name.clone();
                    workload_reference(&workload.namespace, &WorkloadRef { kind, name })
                }),
                project,
                component: components.contains(&workload.namespace),
                near_limit: count.near_limit,
                actions: actions.remove(&workload),
                replicas: count.replicas,
                total: count.total,
                usage: count.usage(),
                workload,
            }
        })
        .collect();
    items.sort_by_key(|item| {
        (
            !item.project,
            std::cmp::Reverse(item.usage.as_ref().and_then(ResourceList::memory_bytes)),
        )
    });
    Ok(Json(NodeServices {
        id: format!("cluster/nodes/{node}/services"),
        items,
        near_limit_percent: near_limit_percent(),
        pod_scan,
        node_usage,
        usage_error,
        errors,
    }))
}
