//! What is on a node before `kubectl drain`, and what waits for a node after it.
//!
//! Nothing is changed and nothing is predicted: `kubectl drain --dry-run=server` says what the
//! eviction API refuses, and the scheduler says why a pod waits.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolume, Pod};
use zeabur_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ClusterPod, ResourceRef};
use zeabur_model::adapters::selector;
use zeabur_model::kernel::names::TOOLS_LABEL;

use super::{bound_volumes, hostname, is_cordoned, kept_on, movable, read_node};
use crate::cluster::node_services::NodeWorkload;
use crate::cluster::{WIDE_LIMIT, optional};
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// What is on a node, and what waits for one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeDrain {
    /// Each service with a pod that a drain evicts, by namespace and name.
    pub services: Vec<DrainedService>,
    /// While the node is cordoned, the pods of the whole cluster that the scheduler finds no node
    /// for. Empty for a node that takes new pods.
    pub waiting: Vec<WaitingPod>,
    /// Not every pod of the cluster was read, so more may wait than `waiting` has.
    pub waiting_partial: bool,
    /// Reads the person was refused; what they would show is left out.
    pub errors: Vec<Status>,
}

/// A service with pods that a drain evicts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DrainedService {
    /// What the pods run for. A `Pod` has no controller, so nothing creates it again, and
    /// `kubectl drain` refuses it without `--force`.
    pub workload: NodeWorkload,
    /// Its pods on the node, those being deleted included: `kubectl drain` waits for them.
    pub pods: Vec<String>,
    /// Its claims bound to a PersistentVolume that only this node has.
    pub local_disks: Vec<String>,
    /// A pod has an `emptyDir`, whose files go with the pod. `kubectl drain` refuses it without
    /// `--delete-emptydir-data`.
    pub empty_dir: bool,
    /// The `PodDisruptionBudget`s that select its pods and allow no disruption now.
    pub budgets: Vec<String>,
    /// The `PodDisruptionBudget`s of a pod that more than one selects. The eviction API answers
    /// `500` for it whatever they allow, so the drain does not finish until only one is left.
    pub conflicting_budgets: Vec<String>,
}

/// A pod the scheduler finds no node for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WaitingPod {
    /// What it runs for.
    pub workload: NodeWorkload,
    /// Its name.
    pub pod: String,
    /// The message of its `PodScheduled` condition, as the scheduler wrote it.
    pub message: String,
}

/// The services a drain of the node would move, with what is only on this node, and the pods that
/// wait for a node while it is cordoned. Reads only; refused reads are in `errors`.
#[utoipa::path(get, path = "/api/v1/cluster/nodes/{node}/drain", tag = "cluster",
    operation_id = "getNodeDrain",
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = NodeDrain),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn read(
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<NodeDrain>, ApiError> {
    let cluster = cluster.as_ref();
    let node = read_node(cluster, &name).await?;
    let (pods, budgets, waiting) = futures_util::join!(
        cluster.node_pods(&name),
        cluster.list::<PodDisruptionBudget>(None),
        waiting(cluster, is_cordoned(&node)),
    );
    let mut errors = Vec::new();
    let failed = |what: &'static str| move |e: ClusterError| ApiError::from(e.into_problem(what));
    let pods = optional(pods, list_of::<Pod>(None), &mut errors)
        .map_err(failed("the node's pods"))?
        .unwrap_or_default();
    let budgets = optional(budgets, list_of::<PodDisruptionBudget>(None), &mut errors)
        .map_err(failed("the PodDisruptionBudgets"))?
        .unwrap_or_default();
    let volumes = optional(
        volumes_of(cluster, &pods).await,
        list_of::<PersistentVolume>(None),
        &mut errors,
    )
    .map_err(failed("the PersistentVolumes"))?
    .unwrap_or_default();
    // A refusal is the one of the node's pods, which `errors` has.
    let (waiting, waiting_partial) = optional(waiting, list_of::<Pod>(None), &mut Vec::new())
        .map_err(failed("the cluster's pods"))?
        .unwrap_or_default();
    Ok(Json(NodeDrain {
        services: services(&pods, &hostname(&node.metadata), &volumes, &budgets)
            .map_err(failed("the node's pods"))?,
        waiting,
        waiting_partial,
        errors,
    }))
}

/// The pods no node takes, and whether the read stopped at its limit; none unless `cordoned`.
async fn waiting(
    cluster: &dyn Cluster,
    cordoned: bool,
) -> Result<(Vec<WaitingPod>, bool), ClusterError> {
    if !cordoned {
        return Ok((Vec::new(), false));
    }
    let resource = ResourceRef::of::<Pod>();
    let read = cluster
        .list_reduced(&resource, None, WIDE_LIMIT, |pod: Pod| waits(&pod))
        .await?
        .unwrap_or_default();
    let pods = read.items.into_iter().filter_map(Result::transpose);
    Ok((pods.collect::<Result<_, _>>()?, read.truncated))
}

fn waits(pod: &Pod) -> Result<Option<WaitingPod>, ClusterError> {
    let conditions = pod
        .status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten());
    let Some(unplaced) = conditions
        .into_iter()
        .find(|c| c.type_ == "PodScheduled" && c.status == "False")
    else {
        return Ok(None);
    };
    Ok(Some(WaitingPod {
        workload: NodeWorkload::of(&ClusterPod::of(pod)?),
        pod: pod.metadata.name.clone().unwrap_or_default(),
        message: unplaced.message.clone().unwrap_or_default(),
    }))
}

/// The services of `pods`, the pods of the node called `host`, that a drain evicts.
fn services(
    pods: &[Pod],
    host: &str,
    volumes: &BTreeMap<String, PersistentVolume>,
    budgets: &[PodDisruptionBudget],
) -> Result<Vec<DrainedService>, ClusterError> {
    let mut services: BTreeMap<NodeWorkload, Vec<&Pod>> = BTreeMap::new();
    for pod in pods {
        let read = ClusterPod::of(pod)?;
        let labels = pod.metadata.labels.as_ref();
        let tools = labels.is_some_and(|l| l.contains_key(TOOLS_LABEL));
        if movable(&read) && !tools {
            services
                .entry(NodeWorkload::of(&read))
                .or_default()
                .push(pod);
        }
    }
    Ok(services
        .into_iter()
        .map(|(workload, pods)| {
            let disks: BTreeSet<&str> = pods
                .iter()
                .flat_map(|pod| claims(pod))
                .filter(|claim| is_local(volumes, host, &workload.namespace, claim))
                .collect();
            let refusing = refusing(&pods, budgets);
            DrainedService {
                local_disks: disks.into_iter().map(str::to_owned).collect(),
                empty_dir: pods.iter().any(|pod| has_empty_dir(pod)),
                budgets: refusing.spent,
                conflicting_budgets: refusing.conflicting,
                pods: pods
                    .iter()
                    .filter_map(|pod| pod.metadata.name.clone())
                    .collect(),
                workload,
            }
        })
        .collect())
}

/// Whether the pod has an `emptyDir`, on disk or in memory: `kubectl drain` refuses both.
fn has_empty_dir(pod: &Pod) -> bool {
    pod.spec
        .iter()
        .flat_map(|s| s.volumes.iter().flatten())
        .any(|v| v.empty_dir.is_some())
}

/// The names of the budgets that keep a drain waiting.
struct Refusing {
    spent: Vec<String>,
    conflicting: Vec<String>,
}

/// What the eviction API refuses for `pods` now. It checks budgets only for a running pod
/// [k8s-eviction].
///
/// [k8s-eviction]: https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/
fn refusing(pods: &[&Pod], budgets: &[PodDisruptionBudget]) -> Refusing {
    let name = |budget: &PodDisruptionBudget| budget.metadata.name.clone().unwrap_or_default();
    let mut spent = BTreeSet::new();
    let mut conflicting = BTreeSet::new();
    for pod in pods {
        let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
        if phase != Some("Running") {
            continue;
        }
        let selecting: Vec<_> = budgets.iter().filter(|b| selects(b, pod)).collect();
        if let [budget] = selecting.as_slice() {
            let status = budget.status.as_ref();
            let none_left = status.is_some_and(|s| s.disruptions_allowed == 0);
            spent.extend(none_left.then(|| name(budget)));
        } else {
            conflicting.extend(selecting.into_iter().map(name));
        }
    }
    Refusing {
        spent: spent.into_iter().collect(),
        conflicting: conflicting.into_iter().collect(),
    }
}

/// Whether `budget` selects `pod`. A budget with no selector selects nothing, one with an empty
/// selector every pod of its namespace [k8s-pdb].
///
/// [k8s-pdb]: https://kubernetes.io/docs/tasks/run-application/configure-pdb/#arbitrary-controllers-and-selectors
fn selects(budget: &PodDisruptionBudget, pod: &Pod) -> bool {
    let none = BTreeMap::new();
    let selector = budget.spec.as_ref().and_then(|s| s.selector.as_ref());
    budget.metadata.namespace == pod.metadata.namespace
        && selector
            .is_some_and(|s| selector::matches(s, pod.metadata.labels.as_ref().unwrap_or(&none)))
}

/// Those of `pods` with a volume that only the node called `host` has.
pub(in crate::cluster) async fn kept_by_volumes<'a>(
    cluster: &dyn Cluster,
    pods: Vec<&'a Pod>,
    host: &str,
) -> Result<Vec<&'a Pod>, ClusterError> {
    let volumes = volumes_of(cluster, pods.iter().copied()).await?;
    let kept = |pod: &&Pod| {
        let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
        claims(pod).any(|claim| is_local(&volumes, host, namespace, claim))
    };
    Ok(pods.into_iter().filter(kept).collect())
}

/// Whether the volume of the claim is one that only the node called `host` has.
fn is_local(
    volumes: &BTreeMap<String, PersistentVolume>,
    host: &str,
    namespace: &str,
    claim: &str,
) -> bool {
    volumes
        .get(&format!("{namespace}/{claim}"))
        .is_some_and(|volume| kept_on(volume, host))
}

/// The volumes behind the claims of `pods`, listed only when there is a claim.
async fn volumes_of(
    cluster: &dyn Cluster,
    pods: impl IntoIterator<Item = &Pod>,
) -> Result<BTreeMap<String, PersistentVolume>, ClusterError> {
    if pods.into_iter().any(|pod| claims(pod).next().is_some()) {
        bound_volumes(cluster).await
    } else {
        Ok(BTreeMap::new())
    }
}

fn claims(pod: &Pod) -> impl Iterator<Item = &str> {
    pod.spec
        .iter()
        .flat_map(|s| s.volumes.iter().flatten())
        .filter_map(|v| Some(v.persistent_volume_claim.as_ref()?.claim_name.as_str()))
}
