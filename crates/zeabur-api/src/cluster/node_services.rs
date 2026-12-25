//! The services with a replica on one node.
//!
//! A person who may list pods in all namespaces gets everything on the node. Any other person gets
//! the projects they may open, and `podScan` is `unreadable`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_kube::{Cluster, ClusterPod};
use zeabur_model::{ObjectReference, ResourceList};

use super::capacity::{self, Amount};
use super::{WIDE_LIMIT, modules, optional, workload_reference};
use crate::error::{ApiError, Problems, list_read};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::problems::{CONCURRENCY, read_projects};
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
}

impl NodeWorkload {
    pub(super) fn of(pod: &ClusterPod) -> Self {
        let (kind, name) = pod
            .workload
            .as_ref()
            .map_or(("Pod", pod.name.as_str()), |w| {
                (w.kind.as_str(), w.name.as_str())
            });
        Self {
            namespace: pod.namespace.clone(),
            kind: kind.to_owned(),
            name: name.to_owned(),
        }
    }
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
    /// Its replicas on this node.
    pub replicas: u64,
    /// Its replicas on every node.
    pub total: u64,
    /// What its replicas on this node use now, with `pods` the number measured. Absent when none
    /// was measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ResourceList>,
}

/// The services on a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeServices {
    /// `cluster/nodes/<node>/services`.
    pub id: String,
    /// Projects first, then what uses the most memory.
    pub items: Vec<NodeService>,
    /// `unreadable` when the person may not list pods in all namespaces: `items` then has only
    /// the projects they may open.
    pub pod_scan: PodScan,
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
    usage: Amount,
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
        count.replicas += u64::from(pod.node_name.as_deref() == Some(node));
    }
    counts.retain(|_, count| count.replicas > 0);
    counts
}

/// The ready replicas of each workload that are not on `node`.
pub(super) fn elsewhere(node: &str, pods: &[ClusterPod]) -> BTreeMap<NodeWorkload, u64> {
    let mut counts = BTreeMap::new();
    for pod in pods.iter().filter(|p| unfinished(p) && p.ready) {
        if pod.node_name.as_deref().is_some_and(|name| name != node) {
            *counts.entry(NodeWorkload::of(pod)).or_default() += 1;
        }
    }
    counts
}

/// The pods of the projects the person may open, for one who may not list pods in all namespaces.
/// `errors` gets why a project or its pods could not be read.
async fn project_pods(
    state: &AppState,
    cluster: &Arc<dyn Cluster>,
    namespaces: &[Namespace],
    errors: &mut Vec<Status>,
) -> Result<Vec<ClusterPod>, ApiError> {
    let reads = read_projects(state, cluster, namespaces.to_vec()).await;
    errors.extend(reads.errors);
    let unread = reads.read.iter().filter_map(|r| r.document.unread("pods"));
    errors.extend(unread.cloned());
    reads
        .read
        .iter()
        .flat_map(|read| &read.snapshot.pods)
        .map(ClusterPod::of)
        .collect::<Result<_, _>>()
        .map_err(|e| ApiError::from(e.into_problem("the pods of your projects")))
}

/// Adds what the pods on the node use to their workloads, from one read of metrics-server, or one
/// for each of `namespaces` when the person may not read all of them.
async fn measure(
    cluster: &dyn Cluster,
    namespaces: Option<BTreeSet<String>>,
    here: &BTreeMap<(&str, &str), NodeWorkload>,
    counts: &mut BTreeMap<NodeWorkload, Count>,
) -> Option<Status> {
    let scopes: Vec<Option<String>> =
        namespaces.map_or_else(|| vec![None], |names| names.into_iter().map(Some).collect());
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
                    let Some(count) = here
                        .get(&(sample.namespace.as_str(), sample.pod.as_str()))
                        .and_then(|workload| counts.get_mut(workload))
                    else {
                        continue;
                    };
                    count.measured += 1;
                    for container in &sample.containers {
                        count.usage.add(Amount {
                            cpu: capacity::millicores(&container.cpu).unwrap_or(0),
                            memory: capacity::bytes(&container.memory).unwrap_or(0),
                        });
                    }
                }
            }
            Err(error) => refusal = Some(error),
        }
    }
    refusal
}

/// The services with a replica on this node, with how many of their replicas are here and the
/// memory those use.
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
    let (pods, namespaces) =
        futures_util::join!(cluster.cluster_pods(WIDE_LIMIT), cluster.namespaces());
    let namespaces = optional(namespaces, list_read("", "namespaces", None), &mut errors)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's namespaces")))?
        .unwrap_or_default();
    let wide = optional(pods, list_read("", "pods", None), &mut errors)
        .map_err(|e| ApiError::from(e.into_problem("the cluster's pods")))?;
    let pod_scan = PodScan::of(wide.as_ref());
    let everywhere = wide.is_some();
    let pods = match wide {
        Some(wide) => wide.pods,
        None => project_pods(&state, &cluster, &namespaces, &mut errors).await?,
    };

    let mut counts = count(&node, &pods);
    let here: BTreeMap<(&str, &str), NodeWorkload> = pods
        .iter()
        .filter(|p| unfinished(p) && p.node_name.as_deref() == Some(node.as_str()))
        .map(|p| ((p.namespace.as_str(), p.name.as_str()), NodeWorkload::of(p)))
        .collect();
    let scopes = (!everywhere).then(|| {
        here.keys()
            .map(|(namespace, _)| (*namespace).to_owned())
            .collect()
    });
    let usage_error = measure(cluster.as_ref(), scopes, &here, &mut counts).await;

    let projects: BTreeSet<&str> = namespaces
        .iter()
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|l| l.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name.as_deref())
        .collect();
    let mut items: Vec<NodeService> = counts
        .into_iter()
        .map(|(workload, count)| NodeService {
            service: workload_reference(&workload.kind, &workload.namespace, &workload.name),
            project: projects.contains(workload.namespace.as_str()),
            replicas: count.replicas,
            total: count.total,
            usage: (count.measured > 0).then(|| {
                ResourceList::amounts(count.usage.cpu, count.usage.memory).with_pods(count.measured)
            }),
            workload,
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
        pod_scan,
        usage_error,
        errors,
    }))
}
