//! Node maintenance: stop scheduling (cordon), resume scheduling (uncordon) and remove the Node.
//!
//! Moving the pods off a node is done with `kubectl drain`; the interface fills the command in
//! the kubectl terminal.
//!
//! A plan reads the node and returns its write: a patch of `spec.unschedulable` that tests the
//! node's `uid`, or a deletion with the `uid` as a precondition. Apply sends it back (a dry run
//! first), so a node replaced since the plan is refused.
//! On a K3s or RKE2 server, deleting the Node also removes its etcd member. The node list also
//! counts each node's pods as `kubectl drain` sees them (`node_pods`), so a cordoned node says
//! whether replicas are still leaving or stay because their volume is only on this node.
//!
//! Everything is read and written as the person: RBAC decides whether they may patch the node
//! (`patch nodes`).

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{Node, PersistentVolume};
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_plan::Write;

use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::writes::{self, ClusterWrite, WriteTarget};

pub mod drain;

const HOSTNAME: &str = "kubernetes.io/hostname";

/// What a plan changes on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NodeAction {
    /// Stop scheduling new pods on it (`spec.unschedulable: true`).
    Cordon,
    /// Schedule new pods on it again.
    Uncordon,
    /// Delete the Node object.
    Remove,
}

/// Why removing a node may hurt. The plan shows each one; apply removes the node anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RemovalWarning {
    /// It is the cluster's only node.
    OnlyNode,
    /// It is the last control-plane node.
    LastControlPlane,
    /// Fewer than three control-plane nodes are left, so one more failure stops the control
    /// plane.
    #[serde(rename_all = "camelCase")]
    FewControlPlanes {
        /// The control-plane nodes left.
        left: u64,
    },
    /// Pods that `kubectl drain` would move are still on it.
    PodsLeft {
        /// How many.
        pods: u64,
    },
    /// Pods on it use a volume that only this node has.
    LocalVolumes {
        /// How many.
        pods: u64,
    },
}

/// The action to plan.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct MaintenanceRequest {
    /// What to do.
    pub action: NodeAction,
}

/// What a plan changes: the write to send to `apply`.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MaintenancePlan {
    /// The write; empty when the node already is as asked.
    pub writes: Vec<ClusterWrite>,
    /// The node.
    pub node: String,
    /// The action.
    pub action: NodeAction,
    /// Whether the node is cordoned now.
    pub cordoned: bool,
    /// For `remove`, why removing it may hurt; empty for the other actions.
    pub warnings: Vec<RemovalWarning>,
}

/// The request of a plan, and its writes.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct MaintenanceApply {
    /// The request the plan was made for.
    pub request: MaintenanceRequest,
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// The node after an apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MaintenanceApplied {
    /// Whether the node is cordoned.
    pub cordoned: bool,
    /// Whether the Node was deleted.
    pub removed: bool,
}

fn is_cordoned(node: &Node) -> bool {
    node.spec
        .as_ref()
        .and_then(|s| s.unschedulable)
        .unwrap_or(false)
}

/// The node's hostname, as volumes' node affinity names it.
fn hostname(node: &Node) -> String {
    node.metadata
        .labels
        .as_ref()
        .and_then(|l| l.get(HOSTNAME))
        .or(node.metadata.name.as_ref())
        .cloned()
        .unwrap_or_default()
}

/// Whether a PersistentVolume can only be used on the node called `host`: every term of its
/// required node affinity asks for that hostname and no other.
fn kept_on(volume: &PersistentVolume, host: &str) -> bool {
    let terms = volume
        .spec
        .as_ref()
        .and_then(|s| s.node_affinity.as_ref())
        .and_then(|a| a.required.as_ref())
        .map(|r| r.node_selector_terms.as_slice())
        .filter(|t| !t.is_empty());
    let Some(terms) = terms else {
        return false;
    };
    terms.iter().all(|term| {
        term.match_expressions.iter().flatten().any(|e| {
            e.key == HOSTNAME
                && e.operator == "In"
                && matches!(e.values.as_deref(), Some([only]) if only == host)
        })
    })
}

fn is_control_plane(node: &Node) -> bool {
    super::roles(node.metadata.labels.as_ref())
        .iter()
        .any(|r| r == "control-plane")
}

/// Why removing the node called `name` may hurt, from the cluster's nodes and the pods on it
/// (`None` when the pods cannot be listed).
fn removal_warnings(name: &str, nodes: &[Node], pods: Option<NodePods>) -> Vec<RemovalWarning> {
    let others: Vec<&Node> = nodes
        .iter()
        .filter(|n| n.metadata.name.as_deref() != Some(name))
        .collect();
    let mut warnings = Vec::new();
    if others.is_empty() {
        warnings.push(RemovalWarning::OnlyNode);
    } else if nodes
        .iter()
        .any(|n| n.metadata.name.as_deref() == Some(name) && is_control_plane(n))
    {
        let left = others.iter().filter(|n| is_control_plane(n)).count() as u64;
        if left == 0 {
            warnings.push(RemovalWarning::LastControlPlane);
        } else if left < 3 {
            warnings.push(RemovalWarning::FewControlPlanes { left });
        }
    }
    if let Some(pods) = pods {
        let staying = pods.moving - pods.leaving;
        if staying > 0 {
            warnings.push(RemovalWarning::PodsLeft { pods: staying });
        }
        if pods.pinned > 0 {
            warnings.push(RemovalWarning::LocalVolumes { pods: pods.pinned });
        }
    }
    warnings
}

/// Reads what [`removal_warnings`] needs; nodes, pods and PersistentVolumes the person may not
/// list leave their warnings out.
async fn read_removal_warnings(cluster: &dyn Cluster, name: &str) -> Vec<RemovalWarning> {
    let (nodes, pods) = futures_util::join!(
        cluster.list::<Node>(None),
        cluster.cluster_pods(super::WIDE_LIMIT)
    );
    let nodes = nodes.unwrap_or_default();
    let pods = match pods {
        Ok(pods) => node_pods(cluster, &nodes, &pods.pods)
            .await
            .ok()
            .map(|mut by_node| by_node.remove(name).unwrap_or_default()),
        Err(_) => None,
    };
    removal_warnings(name, &nodes, pods)
}

/// The node `name` as the cluster stores it.
#[expect(
    clippy::disallowed_types,
    reason = "the YAML of a node keeps the fields a typed Node does not know"
)]
pub(super) async fn find_node(
    cluster: &dyn Cluster,
    name: &str,
) -> Result<DynamicObject, ApiError> {
    let resource = ResourceRef::new("", "v1", "nodes", "Node");
    cluster
        .find_object(&resource, None, name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("the node {name}"),
                get_read("", "nodes", None, name),
            )
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no node {name}."),
            ))
        })
}

async fn read_node(cluster: &dyn Cluster, name: &str) -> Result<Node, ApiError> {
    find_node(cluster, name)
        .await?
        .try_parse::<Node>()
        .map_err(|e| ApiError::from(ClusterError::Decode(e.to_string()).into_problem("a node")))
}

/// Works out what stopping or resuming scheduling, or removing, does to the node, and its write;
/// writes nothing.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/maintenance/plan", tag = "cluster",
    operation_id = "planNodeMaintenance", request_body = MaintenanceRequest,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = MaintenancePlan),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn plan(
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(request): Json<MaintenanceRequest>,
) -> Result<Json<MaintenancePlan>, ApiError> {
    let node = read_node(cluster.as_ref(), &name).await?;
    let warnings = if request.action == NodeAction::Remove {
        read_removal_warnings(cluster.as_ref(), &name).await
    } else {
        Vec::new()
    };
    let target = node_target(&name);
    let writes = match request.action {
        NodeAction::Remove => vec![ClusterWrite::delete(
            target,
            node.metadata.uid.clone(),
            None,
        )],
        NodeAction::Cordon | NodeAction::Uncordon => {
            unschedulable_patch(&node, request.action == NodeAction::Cordon)
                .map(|operations| {
                    ClusterWrite::new(target, Write::Patch { operations }, None, None)
                })
                .into_iter()
                .collect()
        }
    };
    Ok(Json(MaintenancePlan {
        writes,
        cordoned: is_cordoned(&node),
        node: name,
        action: request.action,
        warnings,
    }))
}

fn node_target(name: &str) -> WriteTarget {
    WriteTarget::of(&ResourceRef::of::<Node>(), "", name)
}

/// The JSON Patch that sets the node's `spec.unschedulable` to `cordon`, refused when the node
/// was replaced; `None` when it already is.
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
fn unschedulable_patch(node: &Node, cordon: bool) -> Option<Vec<Value>> {
    if is_cordoned(node) == cordon {
        return None;
    }
    let uid = node.metadata.uid.clone().unwrap_or_default();
    let change = if cordon {
        json!({"op": "add", "path": "/spec/unschedulable", "value": true})
    } else {
        json!({"op": "remove", "path": "/spec/unschedulable"})
    };
    Some(vec![
        json!({"op": "test", "path": "/metadata/uid", "value": uid}),
        change,
    ])
}

/// Whether a plan for `action` on the node `name` makes `write`.
fn out_of_scope(name: &str, action: NodeAction, write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    if !target.is("", "nodes") || target.name != name {
        return Some("the write targets a different node");
    }
    let made = match action {
        NodeAction::Remove => matches!(write.write, Write::Delete { .. }),
        NodeAction::Cordon | NodeAction::Uncordon => matches!(write.write, Write::Patch { .. }),
    };
    (!made).then_some("this action does not make that write")
}

/// Sends the write of a plan: patches `spec.unschedulable`, or deletes the Node it was made for.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/maintenance/apply", tag = "cluster",
    operation_id = "applyNodeMaintenance", request_body = MaintenanceApply,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = MaintenanceApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(apply): Json<MaintenanceApply>,
) -> Result<Json<MaintenanceApplied>, ApiError> {
    let action = apply.request.action;
    writes::in_scope(&apply.writes, |w| out_of_scope(&name, action, w))?;
    writes::apply(&state, cluster.as_ref(), apply.writes).await?;
    if action == NodeAction::Cordon {
        crate::used::tell(&state, zeabur_telemetry::Feature::NodeMaintenance);
    }
    Ok(Json(MaintenanceApplied {
        cordoned: action == NodeAction::Cordon,
        removed: action == NodeAction::Remove,
    }))
}

/// A node's pods as maintenance sees them.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NodePods {
    /// Would move, including those leaving.
    pub(crate) moving: u64,
    /// Being deleted.
    pub(crate) leaving: u64,
    /// Kept by a volume only this node can use; maintenance leaves them unless asked.
    pub(crate) pinned: u64,
}

/// Each node's pods as maintenance sees them, by node name. PersistentVolumes are listed once,
/// and only when a pod has a claim; a refused list is an error, since without it no pod is
/// known to be pinned.
pub(crate) async fn node_pods(
    cluster: &dyn Cluster,
    nodes: &[Node],
    pods: &[zeabur_kube::ClusterPod],
) -> Result<BTreeMap<String, NodePods>, ClusterError> {
    let volumes = if pods.iter().any(|p| !p.claims.is_empty()) {
        bound_volumes(cluster).await?
    } else {
        BTreeMap::new()
    };
    let hosts: BTreeMap<&str, String> = nodes
        .iter()
        .filter_map(|n| Some((n.metadata.name.as_deref()?, hostname(n))))
        .collect();
    let mut out: BTreeMap<String, NodePods> = BTreeMap::new();
    for pod in pods.iter().filter(|p| movable(p)) {
        let Some(node) = &pod.node_name else {
            continue;
        };
        let host = hosts
            .get(node.as_str())
            .map_or(node.as_str(), String::as_str);
        let entry = out.entry(node.clone()).or_default();
        if !pod.terminating && pinned(pod, host, &volumes) {
            entry.pinned += 1;
        } else {
            entry.moving += 1;
            entry.leaving += u64::from(pod.terminating);
        }
    }
    Ok(out)
}

/// Whether maintenance would move a pod listed across the cluster: every unfinished pod but a
/// DaemonSet's and a static pod's mirror.
pub(crate) fn movable(pod: &zeabur_kube::ClusterPod) -> bool {
    !pod.mirror
        && pod.controller.as_deref() != Some("DaemonSet")
        && !matches!(pod.phase.as_deref(), Some("Succeeded" | "Failed"))
}

/// The cluster's PersistentVolumes by the claim bound to them (`namespace/name`, from
/// `spec.claimRef`), in one list.
async fn bound_volumes(
    cluster: &dyn Cluster,
) -> Result<BTreeMap<String, PersistentVolume>, ClusterError> {
    Ok(cluster
        .list::<PersistentVolume>(None)
        .await?
        .into_iter()
        .filter_map(|volume| {
            let claim = volume.spec.as_ref()?.claim_ref.as_ref()?;
            let key = format!("{}/{}", claim.namespace.as_ref()?, claim.name.as_ref()?);
            Some((key, volume))
        })
        .collect())
}

/// Whether a pod listed across the cluster has a claim bound to a volume only the node called
/// `host` can use: maintenance leaves it there unless the person opts in.
fn pinned(
    pod: &zeabur_kube::ClusterPod,
    host: &str,
    volumes: &BTreeMap<String, PersistentVolume>,
) -> bool {
    pod.claims.iter().any(|claim| {
        volumes
            .get(&format!("{}/{claim}", pod.namespace))
            .is_some_and(|volume| kept_on(volume, host))
    })
}

#[cfg(test)]
mod tests {
    use zeabur_kube::k8s_openapi::api::core::v1::Node;

    use super::*;

    fn node(name: &str) -> Node {
        serde_json::from_value(json!({
            "metadata": {"name": name, "uid": format!("uid-{name}"),
                         "labels": {HOSTNAME: name}},
            "spec": {},
            "status": {"conditions": [{"type": "Ready", "status": "True"}],
                       "allocatable": {"cpu": "2", "memory": "4Gi", "pods": "110"}}
        }))
        .unwrap()
    }

    fn local_volume(name: &str, host: &str) -> PersistentVolume {
        serde_json::from_value(json!({"apiVersion": "v1", "kind": "PersistentVolume",
               "metadata": {"name": name},
               "spec": {"hostPath": {"path": "/opt/local-path"},
                        "nodeAffinity": {"required": {"nodeSelectorTerms": [
                            {"matchExpressions": [{"key": HOSTNAME, "operator": "In",
                                                   "values": [host]}]}]}}}}))
        .unwrap()
    }

    #[test]
    fn a_volume_is_kept_on_a_node_only_when_its_affinity_names_that_node_alone() {
        assert!(kept_on(&local_volume("a", "vps-3"), "vps-3"));
        assert!(!kept_on(&local_volume("a", "vps-1"), "vps-3"));
        let mut two = local_volume("a", "vps-3");
        let expressions = two
            .spec
            .as_mut()
            .and_then(|s| s.node_affinity.as_mut())
            .and_then(|a| a.required.as_mut())
            .and_then(|r| r.node_selector_terms.first_mut())
            .and_then(|t| t.match_expressions.as_mut())
            .unwrap();
        expressions[0].values = Some(vec!["vps-3".to_owned(), "vps-1".to_owned()]);
        assert!(!kept_on(&two, "vps-3"));
        let csi: PersistentVolume = serde_json::from_value(json!({"spec": {"csi": {
            "driver": "d", "volumeHandle": "h"}}}))
        .unwrap();
        assert!(!kept_on(&csi, "vps-3"));
    }

    fn server(name: &str) -> Node {
        let mut n = node(name);
        n.metadata.labels.get_or_insert_default().insert(
            "node-role.kubernetes.io/control-plane".to_owned(),
            "true".to_owned(),
        );
        n
    }

    #[test]
    fn removing_the_only_node_warns_once() {
        assert_eq!(
            removal_warnings("vps-1", &[server("vps-1")], None),
            [RemovalWarning::OnlyNode]
        );
    }

    #[test]
    fn removing_the_last_server_warns_but_a_worker_does_not() {
        let nodes = [server("vps-1"), node("vps-2")];
        assert_eq!(
            removal_warnings("vps-1", &nodes, None),
            [RemovalWarning::LastControlPlane]
        );
        assert_eq!(removal_warnings("vps-2", &nodes, None), []);
    }

    #[test]
    fn removing_a_server_warns_while_fewer_than_three_are_left() {
        let three = [server("vps-1"), server("vps-2"), server("vps-3")];
        assert_eq!(
            removal_warnings("vps-3", &three, None),
            [RemovalWarning::FewControlPlanes { left: 2 }]
        );
        let four = [
            three[0].clone(),
            three[1].clone(),
            three[2].clone(),
            server("vps-4"),
        ];
        assert_eq!(removal_warnings("vps-4", &four, None), []);
    }

    #[test]
    fn pods_still_on_the_node_and_on_its_own_volumes_warn() {
        let nodes = [node("vps-1"), node("vps-2")];
        let pods = NodePods {
            moving: 5,
            leaving: 2,
            pinned: 1,
        };
        assert_eq!(
            removal_warnings("vps-2", &nodes, Some(pods)),
            [
                RemovalWarning::PodsLeft { pods: 3 },
                RemovalWarning::LocalVolumes { pods: 1 }
            ]
        );
        let gone = NodePods {
            moving: 2,
            leaving: 2,
            pinned: 0,
        };
        assert_eq!(removal_warnings("vps-2", &nodes, Some(gone)), []);
    }

    #[test]
    fn cordoning_tests_the_nodes_uid_and_resuming_removes_the_field() {
        let mut n = node("vps-3");
        let patch = unschedulable_patch(&n, true).unwrap();
        assert_eq!(
            patch,
            [
                json!({"op": "test", "path": "/metadata/uid", "value": "uid-vps-3"}),
                json!({"op": "add", "path": "/spec/unschedulable", "value": true}),
            ]
        );
        assert_eq!(unschedulable_patch(&n, false), None);
        n.spec.get_or_insert_default().unschedulable = Some(true);
        assert_eq!(unschedulable_patch(&n, true), None);
        assert_eq!(
            unschedulable_patch(&n, false).unwrap()[1],
            json!({"op": "remove", "path": "/spec/unschedulable"})
        );
    }
}
