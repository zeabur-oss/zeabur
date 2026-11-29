//! Node maintenance: stop scheduling (cordon), resume scheduling (uncordon) and remove the Node.
//!
//! Moving the pods off a node is done with `kubectl drain`; the interface fills the command in
//! the kubectl terminal.
//!
//! A plan reads the node and says what it will do, with a token bound to the person, the node's
//! `uid` and the action. Apply patches `spec.unschedulable` or deletes the Node (a dry run first).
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
use zeabur_core::problem::{Denied, Kind, MEDIA_TYPE as PROBLEM, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Node;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, ObjectTarget, Preconditions, ResourceRef, WriteBody,
    WriteRequest,
};

use crate::error::{ApiError, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::plan_token::{self as token, TokenError};
use crate::projects::writes::token_problem;

/// Sealed plans of this module start with this, so no other plan's token opens as one.
const PREFIX: &str = "d1.";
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
#[serde(tag = "kind", rename_all = "camelCase")]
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

/// What a plan changes, and the token that applies it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MaintenancePlan {
    /// Send this to `apply` to carry out exactly this plan.
    pub token: String,
    /// When the token stops working.
    pub expires_at: Timestamp,
    /// The node.
    pub node: String,
    /// The action.
    pub action: NodeAction,
    /// Whether the node is cordoned now.
    pub cordoned: bool,
    /// For `remove`, why removing it may hurt; empty for the other actions.
    pub warnings: Vec<RemovalWarning>,
}

/// The token of a plan.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct MaintenanceApply {
    /// The token `plan` returned.
    pub token: String,
}

/// The node after an apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MaintenanceApplied {
    /// Whether the node is cordoned.
    pub cordoned: bool,
    /// Whether the Node was deleted.
    pub removed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    person: String,
    groups: Vec<String>,
    node: String,
    node_uid: String,
    action: NodeAction,
    expires_at: i64,
}

fn text<'a>(object: &'a Value, path: &str) -> &'a str {
    object.pointer(path).and_then(Value::as_str).unwrap_or("")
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
fn kept_on(volume: &Value, host: &str) -> bool {
    let terms = volume
        .pointer("/spec/nodeAffinity/required/nodeSelectorTerms")
        .and_then(Value::as_array);
    let Some(terms) = terms.filter(|t| !t.is_empty()) else {
        return false;
    };
    terms.iter().all(|term| {
        term.get("matchExpressions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|e| {
                let values: Vec<&str> = e
                    .get("values")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                text(e, "/key") == HOSTNAME && text(e, "/operator") == "In" && values == [host]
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

/// Reads what [`removal_warnings`] needs; nodes and pods the person may not list leave their
/// warnings out.
async fn read_removal_warnings(cluster: &dyn Cluster, name: &str) -> Vec<RemovalWarning> {
    let (nodes, pods) = futures_util::join!(
        cluster.list::<Node>(None),
        cluster.cluster_pods(super::WIDE_LIMIT)
    );
    let nodes = nodes.unwrap_or_default();
    let pods = match pods {
        Ok(pods) => Some(
            node_pods(cluster, &nodes, &pods.pods)
                .await
                .remove(name)
                .unwrap_or_default(),
        ),
        Err(_) => None,
    };
    removal_warnings(name, &nodes, pods)
}

fn values(objects: Option<Vec<zeabur_kube::DynamicObject>>) -> Vec<Value> {
    objects
        .unwrap_or_default()
        .iter()
        .filter_map(|o| serde_json::to_value(o).ok())
        .collect()
}

async fn read_node(cluster: &dyn Cluster, name: &str) -> Result<Node, ApiError> {
    let resource = ResourceRef::new("", "v1", "nodes", "Node");
    let object = cluster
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
        })?;
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .map_err(|e| ApiError::from(ClusterError::Decode(e.to_string()).into_problem("a node")))
}

fn plan_key(state: &AppState) -> Result<std::sync::Arc<token::PlanKey>, ApiError> {
    state.plan_key.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a token key when it started, so it cannot plan changes.",
        ))
    })
}

/// Works out what stopping or resuming scheduling does to the node, and a token to apply it;
/// writes nothing.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/maintenance/plan", tag = "cluster",
    operation_id = "planNodeMaintenance", request_body = MaintenanceRequest,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = MaintenancePlan),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(request): Json<MaintenanceRequest>,
) -> Result<Json<MaintenancePlan>, ApiError> {
    let sealing = plan_key(&state)?;
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let node = read_node(cluster.as_ref(), &name).await?;
    let warnings = if request.action == NodeAction::Remove {
        read_removal_warnings(cluster.as_ref(), &name).await
    } else {
        Vec::new()
    };
    let expires_at = token::expiry((state.clock)())?;
    let claims = Claims {
        person: identity.username,
        groups: identity.groups,
        node: name.clone(),
        node_uid: node.metadata.uid.clone().unwrap_or_default(),
        action: request.action,
        expires_at: expires_at.as_second(),
    };
    let token = token::sign_as(&sealing, PREFIX, &claims).map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "The system random number generator failed, so Zeabur could not seal the plan.",
        ))
    })?;
    Ok(Json(MaintenancePlan {
        token,
        expires_at,
        cordoned: is_cordoned(&node),
        node: name,
        action: request.action,
        warnings,
    }))
}

fn node_target(name: &str) -> ObjectTarget {
    ObjectTarget {
        api_version: "v1".to_owned(),
        kind: "Node".to_owned(),
        plural: "nodes".to_owned(),
        namespace: String::new(),
        name: name.to_owned(),
    }
}

/// The JSON Patch that sets the node's `spec.unschedulable` to `cordon`, refused when the node
/// was replaced; `None` when it already is.
fn unschedulable_patch(node: &Node, cordon: bool) -> Option<Value> {
    if is_cordoned(node) == cordon {
        return None;
    }
    let uid = node.metadata.uid.clone().unwrap_or_default();
    let change = if cordon {
        json!({"op": "add", "path": "/spec/unschedulable", "value": true})
    } else {
        json!({"op": "remove", "path": "/spec/unschedulable"})
    };
    Some(json!([{"op": "test", "path": "/metadata/uid", "value": uid}, change]))
}

/// Sends `body` to the node as a dry run, then for real.
async fn write_node(
    cluster: &dyn Cluster,
    name: &str,
    verb: &str,
    body: WriteBody,
) -> Result<(), ApiError> {
    for dry_run in [true, false] {
        let write = WriteRequest {
            target: node_target(name),
            body: body.clone(),
            dry_run,
        };
        cluster.write(&write).await.map_err(|error| {
            read_problem(
                error,
                &format!("the node {name}"),
                Denied {
                    verb: verb.to_owned(),
                    group: String::new(),
                    resource: "nodes".to_owned(),
                    name: Some(name.to_owned()),
                    namespace: None,
                },
            )
        })?;
    }
    Ok(())
}

/// Opens a token, checks that the same person sends it and that it has not expired, and reads its
/// node, refusing one that was replaced.
async fn opened(
    state: &AppState,
    cluster: &dyn Cluster,
    name: &str,
    token: &str,
) -> Result<(Claims, Node), ApiError> {
    let sealing = plan_key(state)?;
    let claims: Claims = token::open_as(&sealing, PREFIX, token).map_err(token_problem)?;
    if (state.clock)().as_second() >= claims.expires_at {
        return Err(token_problem(TokenError::Expired));
    }
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    if (identity.username.as_str(), identity.groups.as_slice())
        != (claims.person.as_str(), claims.groups.as_slice())
    {
        return Err(ApiError::from(Problem::new(
            Kind::Forbidden,
            "Someone else made this plan, or you made it with other group memberships.",
        )));
    }
    if claims.node != name {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("This plan is for the node {}, not {name}.", claims.node),
        )));
    }
    let node = read_node(cluster, name).await?;
    if node.metadata.uid.as_deref().unwrap_or_default() != claims.node_uid {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!("The node {name} was replaced after the plan was made."),
        )));
    }
    Ok((claims, node))
}

/// Carries out a plan by its token: patches `spec.unschedulable`, or deletes the Node it was
/// made for.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/maintenance/apply", tag = "cluster",
    operation_id = "applyNodeMaintenance", request_body = MaintenanceApply,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = MaintenanceApplied),
              (status = 400, body = Problem, content_type = PROBLEM),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 409, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(request): Json<MaintenanceApply>,
) -> Result<Json<MaintenanceApplied>, ApiError> {
    let (claims, node) = opened(&state, cluster.as_ref(), &name, &request.token).await?;
    if claims.action == NodeAction::Remove {
        let preconditions = Preconditions {
            uid: node.metadata.uid.clone(),
            ..Preconditions::default()
        };
        write_node(
            cluster.as_ref(),
            &name,
            "delete",
            WriteBody::Delete(preconditions),
        )
        .await?;
        return Ok(Json(MaintenanceApplied {
            cordoned: is_cordoned(&node),
            removed: true,
        }));
    }
    let cordon = claims.action == NodeAction::Cordon;
    if let Some(patch) = unschedulable_patch(&node, cordon) {
        write_node(
            cluster.as_ref(),
            &name,
            "patch",
            WriteBody::JsonPatch(patch),
        )
        .await?;
    }
    if cordon {
        crate::used::tell(&state, zeabur_telemetry::Feature::NodeMaintenance);
    }
    Ok(Json(MaintenanceApplied {
        cordoned: cordon,
        removed: false,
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
/// and only when a pod has a claim.
pub(crate) async fn node_pods(
    cluster: &dyn Cluster,
    nodes: &[Node],
    pods: &[zeabur_kube::ClusterPod],
) -> BTreeMap<String, NodePods> {
    let volumes = if pods.iter().any(|p| !p.claims.is_empty()) {
        bound_volumes(cluster).await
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
    out
}

/// Whether maintenance would move a pod listed across the cluster: every unfinished pod but a
/// DaemonSet's and a static pod's mirror.
pub(crate) fn movable(pod: &zeabur_kube::ClusterPod) -> bool {
    !pod.mirror
        && pod.controller.as_deref() != Some("DaemonSet")
        && !matches!(pod.phase.as_deref(), Some("Succeeded" | "Failed"))
}

/// The cluster's PersistentVolumes by the claim bound to them (`namespace/name`, from
/// `spec.claimRef`), in one list; empty when the person may not list them, so no pod counts as
/// pinned.
async fn bound_volumes(cluster: &dyn Cluster) -> BTreeMap<String, Value> {
    let resource = ResourceRef::new("", "v1", "persistentvolumes", "PersistentVolume");
    let listed = cluster.list_objects(&resource, None).await.ok().flatten();
    values(listed)
        .into_iter()
        .filter_map(|volume| {
            let namespace = volume.pointer("/spec/claimRef/namespace")?.as_str()?;
            let claim = volume.pointer("/spec/claimRef/name")?.as_str()?;
            Some((format!("{namespace}/{claim}"), volume))
        })
        .collect()
}

/// Whether a pod listed across the cluster has a claim bound to a volume only the node called
/// `host` can use: maintenance leaves it there unless the person opts in.
fn pinned(pod: &zeabur_kube::ClusterPod, host: &str, volumes: &BTreeMap<String, Value>) -> bool {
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

    fn local_volume(name: &str, host: &str) -> Value {
        json!({"apiVersion": "v1", "kind": "PersistentVolume",
               "metadata": {"name": name},
               "spec": {"hostPath": {"path": "/opt/local-path"},
                        "nodeAffinity": {"required": {"nodeSelectorTerms": [
                            {"matchExpressions": [{"key": HOSTNAME, "operator": "In",
                                                   "values": [host]}]}]}}}})
    }

    #[test]
    fn a_volume_is_kept_on_a_node_only_when_its_affinity_names_that_node_alone() {
        assert!(kept_on(&local_volume("a", "vps-3"), "vps-3"));
        assert!(!kept_on(&local_volume("a", "vps-1"), "vps-3"));
        let mut two = local_volume("a", "vps-3");
        two["spec"]["nodeAffinity"]["required"]["nodeSelectorTerms"][0]["matchExpressions"][0]["values"] =
            json!(["vps-3", "vps-1"]);
        assert!(!kept_on(&two, "vps-3"));
        assert!(!kept_on(&json!({"spec": {"csi": {}}}), "vps-3"));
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
            json!([{"op": "test", "path": "/metadata/uid", "value": "uid-vps-3"},
                   {"op": "add", "path": "/spec/unschedulable", "value": true}])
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
