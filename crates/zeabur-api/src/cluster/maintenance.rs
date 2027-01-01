//! Node maintenance: stop scheduling (cordon), resume scheduling (uncordon) and remove the Node.
//!
//! Moving the pods off a node is done with `kubectl drain`; the interface fills the command in
//! the kubectl terminal.
//!
//! A plan reads the node and returns its write: a patch of `spec.unschedulable` that tests the
//! node's `uid`, or a deletion with the `uid` as a precondition. Apply sends it back (a dry run
//! first), so a node replaced since the plan is refused.
//! On a K3s or RKE2 server, deleting the Node also removes its etcd member. The node list also
//! counts each node's pods as `kubectl drain` sees them (`count_pods`), so a cordoned node says
//! whether replicas are still on it.
//!
//! Everything is read and written as the person: RBAC decides whether they may patch the node
//! (`patch nodes`).

use std::collections::BTreeMap;

use axum::extract::State;
use json_patch::PatchOperation;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::apps::v1::DaemonSet;
use zeabur_kube::k8s_openapi::api::core::v1::{Node, PersistentVolume, Pod};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, ClusterPod, DynamicObject, ObjectTarget, ResourceRef,
};
use zeabur_model::node_match::{HOSTNAME, only_host};
use zeabur_plan::Write;
use zeabur_plan::json::{add, remove, test};

use crate::error::{ApiError, Problems, get_read, list_of, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::views::unread;
use crate::writes::{self, ClusterWrite};

pub mod drain;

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

/// Why stopping or removing a node may hurt. The plan shows each one; apply goes on anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum MaintenanceWarning {
    /// It is the cluster's only node.
    OnlyNode,
    /// It is the last control-plane node.
    LastControlPlane,
    /// Without it, etcd has no majority, so the control plane stops.
    NoMajority,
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
    /// Claims bound to a PersistentVolume that only this node has, whether a pod uses them now or
    /// not.
    LocalDisks {
        /// The claims, as `namespace/name`.
        disks: Vec<String>,
    },
    /// The cluster's nodes were not read, so it may be the only one or the last control-plane
    /// node.
    ServersNotChecked,
    /// The pods or the PersistentVolumes were not read, so data may be only on this node.
    DataNotChecked,
}

/// A command that takes a removed machine out of the cluster. Without it the kubelet registers
/// the node again at its next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaveCommand {
    /// Whose command it is. The node does not say which one set the machine up.
    pub by: LeaveTool,
    /// The command to run on the machine.
    pub command: String,
    /// It also deletes the `local-path` volumes on the machine.
    pub deletes_volumes: bool,
}

/// What set a machine up. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LeaveTool {
    /// Zeatend.
    Zeatend,
    /// The distribution's own installer.
    Distribution,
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
    /// Why it may hurt. `cordon` has only those about the machine being off, `uncordon` none.
    pub warnings: Vec<MaintenanceWarning>,
    /// For `remove`, what to run on the machine afterwards; empty when the distribution is not
    /// one Zeabur knows, and for the other actions.
    pub leave: Vec<LeaveCommand>,
    /// The reads that failed, which leave `warnings` incomplete.
    pub errors: Vec<Status>,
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
pub(super) fn hostname(node: &ObjectMeta) -> String {
    node.labels
        .as_ref()
        .and_then(|l| l.get(HOSTNAME))
        .or(node.name.as_ref())
        .cloned()
        .unwrap_or_default()
}

/// Whether a PersistentVolume can only be used on the node called `host`.
fn kept_on(volume: &PersistentVolume, host: &str) -> bool {
    only_host(volume) == Some(host)
}

fn is_control_plane(node: &Node) -> bool {
    super::roles(node.metadata.labels.as_ref())
        .iter()
        .any(|r| r == "control-plane")
}

/// The commands that take the machine of `node` out of the cluster.
///
/// K3s has one script for a server and one for an agent [k3s-uninstall], RKE2 one for both
/// [rke2-uninstall]. The one of K3s deletes its data directory, where its `local-path` keeps the
/// volumes. Zeatend keeps those.
///
/// [k3s-uninstall]: https://docs.k3s.io/installation/uninstall
/// [rke2-uninstall]: https://docs.rke2.io/install/uninstall
fn leave_commands(node: &Node) -> Vec<LeaveCommand> {
    let version = node
        .status
        .as_ref()
        .and_then(|s| s.node_info.as_ref())
        .map_or("", |info| info.kubelet_version.as_str());
    let distribution = super::distribution(version);
    let script = match distribution.as_deref() {
        Some("k3s") if is_control_plane(node) => Some("/usr/local/bin/k3s-uninstall.sh"),
        Some("k3s") => Some("/usr/local/bin/k3s-agent-uninstall.sh"),
        Some("rke2") => Some("rke2-uninstall.sh"),
        Some("kubesolo") => None,
        _ => return Vec::new(),
    };
    let zeatend = LeaveCommand {
        by: LeaveTool::Zeatend,
        command: "sudo zeatend uninstall".to_owned(),
        deletes_volumes: false,
    };
    std::iter::once(zeatend)
        .chain(script.map(|script| LeaveCommand {
            by: LeaveTool::Distribution,
            command: format!("sudo {script}"),
            deletes_volumes: distribution.as_deref() == Some("k3s"),
        }))
        .collect()
}

/// Why the machine called `name` being off may hurt, from the cluster's nodes.
fn off_warnings(name: &str, nodes: &[Node]) -> Vec<MaintenanceWarning> {
    node_warnings(name, nodes, NodeAction::Cordon)
}

fn removal_warnings(name: &str, nodes: &[Node]) -> Vec<MaintenanceWarning> {
    node_warnings(name, nodes, NodeAction::Remove)
}

/// Whether etcd loses its majority when the machine is off or removed. etcd needs more than
/// half of its members [etcd-quorum].
///
/// K3s and RKE2 label the nodes that run etcd. Without the label, K3s keeps its data in another
/// database, and another distribution runs etcd on its control-plane nodes.
///
/// [etcd-quorum]: https://etcd.io/docs/v3.6/faq/#what-is-failure-tolerance
fn stops_etcd(name: &str, nodes: &[Node], action: NodeAction) -> bool {
    let with_role = |role: &str| -> Vec<&Node> {
        nodes
            .iter()
            .filter(|n| {
                super::roles(n.metadata.labels.as_ref())
                    .iter()
                    .any(|r| r == role)
            })
            .collect()
    };
    let k3s = nodes.iter().any(|n| {
        let info = n.status.as_ref().and_then(|s| s.node_info.as_ref());
        info.is_some_and(|i| super::distribution(&i.kubelet_version).as_deref() == Some("k3s"))
    });
    let mut members = with_role("etcd");
    if members.is_empty() && !k3s {
        members = with_role("control-plane");
    }
    let is_it = |n: &Node| n.metadata.name.as_deref() == Some(name);
    if !members.iter().any(|n| is_it(n)) {
        return false;
    }
    let left = members.iter().filter(|n| !is_it(n) && is_ready(n)).count();
    let size = members.len() - usize::from(action == NodeAction::Remove);
    left <= size / 2
}

pub(crate) fn is_ready(node: &Node) -> bool {
    node.status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .any(|c| c.type_ == "Ready" && c.status == "True")
}

/// Why the cluster may miss the node called `name`, from the cluster's nodes.
fn node_warnings(name: &str, nodes: &[Node], action: NodeAction) -> Vec<MaintenanceWarning> {
    let others: Vec<&Node> = nodes
        .iter()
        .filter(|n| n.metadata.name.as_deref() != Some(name))
        .collect();
    if others.is_empty() {
        return vec![MaintenanceWarning::OnlyNode];
    }
    let control_plane = nodes
        .iter()
        .any(|n| n.metadata.name.as_deref() == Some(name) && is_control_plane(n));
    let left = others.iter().filter(|n| is_control_plane(n)).count() as u64;
    if control_plane && left == 0 {
        vec![MaintenanceWarning::LastControlPlane]
    } else if stops_etcd(name, nodes, action) {
        vec![MaintenanceWarning::NoMajority]
    } else if control_plane && action == NodeAction::Remove && left < 3 {
        vec![MaintenanceWarning::FewControlPlanes { left }]
    } else {
        Vec::new()
    }
}

/// What `warnings` says of the cluster's nodes, or that they were not read.
async fn read_nodes(
    cluster: &dyn Cluster,
    errors: &mut Vec<Status>,
    warnings: impl FnOnce(&[Node]) -> Vec<MaintenanceWarning>,
) -> Vec<MaintenanceWarning> {
    match cluster.list::<Node>(None).await {
        Ok(nodes) => warnings(&nodes),
        Err(error) => {
            errors.push(unread(list_of::<Node>(None), error));
            vec![MaintenanceWarning::ServersNotChecked]
        }
    }
}

/// What is still on `node`, called `name`: the pods a drain would move and the data only it has.
async fn read_left(
    cluster: &dyn Cluster,
    name: &str,
    node: &Node,
    errors: &mut Vec<Status>,
) -> Vec<MaintenanceWarning> {
    let (pods, volumes) = futures_util::join!(cluster.node_pods(name), bound_volumes(cluster));
    let pods = pods.and_then(|pods| {
        pods.iter()
            .map(ClusterPod::of)
            .collect::<Result<Vec<_>, _>>()
    });
    let mut warnings = Vec::new();
    let read_all = pods.is_ok() && volumes.is_ok();
    match pods {
        Ok(pods) => {
            let pods = pods.iter().filter(|p| movable(p) && !p.terminating).count() as u64;
            warnings.extend((pods > 0).then_some(MaintenanceWarning::PodsLeft { pods }));
        }
        Err(error) => errors.push(unread(list_of::<Pod>(None), error)),
    }
    match volumes {
        Ok(mut volumes) => {
            let host = hostname(&node.metadata);
            volumes.retain(|_, volume| kept_on(volume, &host));
            let disks: Vec<String> = volumes.into_keys().collect();
            warnings
                .extend((!disks.is_empty()).then_some(MaintenanceWarning::LocalDisks { disks }));
        }
        Err(error) => errors.push(unread(list_of::<PersistentVolume>(None), error)),
    }
    if !read_all {
        warnings.push(MaintenanceWarning::DataNotChecked);
    }
    warnings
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
    typed(find_node(cluster, name).await?)
}

#[expect(
    clippy::disallowed_types,
    reason = "the node as kube-apiserver answered it"
)]
fn typed(node: DynamicObject) -> Result<Node, ApiError> {
    node.try_parse::<Node>()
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
    let mut errors = Vec::new();
    let (warnings, leave) = match request.action {
        NodeAction::Remove => {
            let cluster = cluster.as_ref();
            let mut warnings =
                read_nodes(cluster, &mut errors, |nodes| removal_warnings(&name, nodes)).await;
            warnings.extend(read_left(cluster, &name, &node, &mut errors).await);
            (warnings, leave_commands(&node))
        }
        NodeAction::Cordon => {
            let off = |nodes: &[Node]| off_warnings(&name, nodes);
            (
                read_nodes(cluster.as_ref(), &mut errors, off).await,
                Vec::new(),
            )
        }
        NodeAction::Uncordon => (Vec::new(), Vec::new()),
    };
    let target = node_target(&name);
    let mut writes = match request.action {
        NodeAction::Remove => vec![ClusterWrite::delete(target, node.metadata.uid.clone())],
        NodeAction::Cordon | NodeAction::Uncordon => {
            unschedulable_patch(&node, request.action == NodeAction::Cordon)
                .map(|operations| {
                    let write = Write::patch(node.metadata.uid.as_deref(), operations);
                    ClusterWrite::new(target, write)
                })
                .into_iter()
                .collect()
        }
    };
    writes::review(cluster.as_ref(), &mut writes).await?;
    Ok(Json(MaintenancePlan {
        writes,
        cordoned: is_cordoned(&node),
        node: name,
        action: request.action,
        warnings,
        leave,
        errors,
    }))
}

pub(super) fn node_target(name: &str) -> ObjectTarget {
    ResourceRef::of::<Node>().target("", name)
}

/// The JSON Patch that sets the node's `spec.unschedulable` to `cordon`, refused when the node
/// was replaced; `None` when it already is.
fn unschedulable_patch(node: &Node, cordon: bool) -> Option<Vec<PatchOperation>> {
    if is_cordoned(node) == cordon {
        return None;
    }
    let uid = node.metadata.uid.clone().unwrap_or_default();
    let change = if cordon {
        add("/spec/unschedulable", json!(true))
    } else {
        remove("/spec/unschedulable")
    };
    Some(vec![test("/metadata/uid", json!(uid)), change])
}

/// Whether a plan for `action` on the node `name` makes `write`.
fn out_of_scope(name: &str, action: NodeAction, write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    if !target.resource.is("", "nodes") || target.name != name {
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
    writes::apply(&state, &cluster, apply.writes).await?;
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
}

/// Each node's pods as maintenance sees them, by node name.
pub(crate) fn count_pods(pods: &[ClusterPod]) -> BTreeMap<String, NodePods> {
    let mut out: BTreeMap<String, NodePods> = BTreeMap::new();
    for pod in pods.iter().filter(|p| movable(p)) {
        let Some(node) = &pod.node_name else {
            continue;
        };
        let entry = out.entry(node.clone()).or_default();
        entry.moving += 1;
        entry.leaving += u64::from(pod.terminating);
    }
    out
}

/// Whether maintenance would move a pod listed across the cluster: every unfinished pod but a
/// DaemonSet's and a static pod's mirror. `OpenKruise` has a DaemonSet of its own, which also
/// starts its pod on the same node again.
pub(crate) fn movable(pod: &ClusterPod) -> bool {
    let on_every_node = pod.workload.as_ref().is_some_and(|w| {
        w.object.kind == DaemonSet::KIND
            && [DaemonSet::GROUP, "apps.kruise.io"].contains(&w.object.group.as_str())
    });
    !pod.mirror && !on_every_node && !matches!(pod.phase.as_deref(), Some("Succeeded" | "Failed"))
}

/// The cluster's PersistentVolumes by the claim bound to them (`namespace/name`, from
/// `spec.claimRef`), in one list. A volume keeps its `claimRef` after its claim is deleted; those
/// are left out.
pub(super) async fn bound_volumes(
    cluster: &dyn Cluster,
) -> Result<BTreeMap<String, PersistentVolume>, ClusterError> {
    Ok(cluster
        .list::<PersistentVolume>(None)
        .await?
        .into_iter()
        .filter(|volume| {
            let phase = volume.status.as_ref().and_then(|s| s.phase.as_deref());
            !matches!(phase, Some("Released" | "Failed"))
        })
        .filter_map(|volume| {
            let claim = volume.spec.as_ref()?.claim_ref.as_ref()?;
            let key = format!("{}/{}", claim.namespace.as_ref()?, claim.name.as_ref()?);
            Some((key, volume))
        })
        .collect())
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
    fn a_pod_that_every_node_has_does_not_move() {
        let moves = |api_version: &str, kind: &str| {
            let pod: Pod = serde_json::from_value(json!({
                "metadata": {"name": "agent-x", "ownerReferences": [{"apiVersion": api_version,
                    "kind": kind, "name": "agent", "uid": "o", "controller": true}]},
                "spec": {"containers": []}
            }))
            .unwrap();
            movable(&ClusterPod::of(&pod).unwrap())
        };
        assert!(!moves("apps/v1", "DaemonSet"));
        assert!(!moves("apps.kruise.io/v1alpha1", "DaemonSet"));
        assert!(moves("example.com/v1", "DaemonSet"));
        assert!(moves("apps/v1", "StatefulSet"));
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
            removal_warnings("vps-1", &[server("vps-1")]),
            [MaintenanceWarning::OnlyNode]
        );
    }

    #[test]
    fn removing_the_last_server_warns_but_a_worker_does_not() {
        let nodes = [server("vps-1"), node("vps-2")];
        assert_eq!(
            removal_warnings("vps-1", &nodes),
            [MaintenanceWarning::LastControlPlane]
        );
        assert_eq!(removal_warnings("vps-2", &nodes), []);
    }

    #[test]
    fn a_machine_that_is_off_warns_only_when_the_cluster_stops_with_it() {
        assert_eq!(
            off_warnings("vps-1", &[server("vps-1"), node("vps-2")]),
            [MaintenanceWarning::LastControlPlane]
        );
    }

    #[test]
    fn a_machine_that_is_off_warns_when_etcd_loses_its_majority() {
        let not_ready = |mut n: Node| {
            n.status.get_or_insert_default().conditions = None;
            n
        };
        let two = [server("vps-1"), server("vps-2"), node("vps-3")];
        assert_eq!(
            off_warnings("vps-1", &two),
            [MaintenanceWarning::NoMajority]
        );
        assert_eq!(off_warnings("vps-3", &two), [], "a worker is no member");

        let three = [server("vps-1"), server("vps-2"), server("vps-3")];
        assert_eq!(off_warnings("vps-1", &three), []);
        let one_down = [server("vps-1"), server("vps-2"), not_ready(server("vps-3"))];
        assert_eq!(
            off_warnings("vps-1", &one_down),
            [MaintenanceWarning::NoMajority]
        );
    }

    #[test]
    fn removal_needs_a_majority_of_the_members_that_stay() {
        let mut down = server("c");
        down.status.get_or_insert_default().conditions = None;
        let nodes = [server("a"), server("b"), down];
        assert!(removal_warnings("a", &nodes).contains(&MaintenanceWarning::NoMajority));
        assert!(!removal_warnings("c", &nodes).contains(&MaintenanceWarning::NoMajority));
        assert!(!removal_warnings("a", &nodes[..2]).contains(&MaintenanceWarning::NoMajority));
    }

    #[test]
    fn k3s_without_the_etcd_role_has_its_data_elsewhere() {
        let k3s = |etcd: bool, name: &str| {
            let mut n = server(name);
            let status = n.status.get_or_insert_default();
            status.node_info.get_or_insert_default().kubelet_version = "v1.34.10+k3s1".to_owned();
            if etcd {
                let labels = n.metadata.labels.get_or_insert_default();
                labels.insert("node-role.kubernetes.io/etcd".to_owned(), "true".to_owned());
            }
            n
        };
        assert_eq!(off_warnings("a", &[k3s(false, "a"), k3s(false, "b")]), []);
        assert_eq!(
            off_warnings("a", &[k3s(true, "a"), k3s(true, "b")]),
            [MaintenanceWarning::NoMajority]
        );
    }

    #[test]
    fn the_command_for_a_removed_machine_follows_its_distribution_and_role() {
        let commands = |mut n: Node, version: &str| -> Vec<(String, bool)> {
            let info = n.status.get_or_insert_default();
            info.node_info.get_or_insert_default().kubelet_version = version.to_owned();
            leave_commands(&n)
                .into_iter()
                .map(|c| (c.command, c.deletes_volumes))
                .collect()
        };
        let zeatend = || ("sudo zeatend uninstall".to_owned(), false);
        assert_eq!(
            commands(node("vps-2"), "v1.34.10+k3s1"),
            [
                zeatend(),
                (
                    "sudo /usr/local/bin/k3s-agent-uninstall.sh".to_owned(),
                    true
                )
            ]
        );
        assert_eq!(
            commands(server("vps-1"), "v1.34.10+k3s1"),
            [
                zeatend(),
                ("sudo /usr/local/bin/k3s-uninstall.sh".to_owned(), true)
            ]
        );
        assert_eq!(
            commands(node("vps-2"), "v1.34.10+rke2r1"),
            [zeatend(), ("sudo rke2-uninstall.sh".to_owned(), false)]
        );
        assert_eq!(commands(node("vps-2"), "v1.34.10"), []);
    }

    #[test]
    fn removing_a_server_warns_while_fewer_than_three_are_left() {
        let three = [server("vps-1"), server("vps-2"), server("vps-3")];
        assert_eq!(
            removal_warnings("vps-3", &three),
            [MaintenanceWarning::FewControlPlanes { left: 2 }]
        );
        let four = [
            three[0].clone(),
            three[1].clone(),
            three[2].clone(),
            server("vps-4"),
        ];
        assert_eq!(removal_warnings("vps-4", &four), []);
    }

    #[test]
    fn cordoning_tests_the_nodes_uid_and_resuming_removes_the_field() {
        let mut n = node("vps-3");
        let patch = unschedulable_patch(&n, true).unwrap();
        assert_eq!(
            patch,
            [
                test("/metadata/uid", json!("uid-vps-3")),
                add("/spec/unschedulable", json!(true)),
            ]
        );
        assert_eq!(unschedulable_patch(&n, false), None);
        n.spec.get_or_insert_default().unschedulable = Some(true);
        assert_eq!(unschedulable_patch(&n, true), None);
        assert_eq!(
            unschedulable_patch(&n, false).unwrap()[1],
            remove("/spec/unschedulable")
        );
    }
}
