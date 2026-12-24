//! What `kubectl drain` would meet on a node, read before the person runs it. Nothing is
//! changed.
//!
//! Two different stops: the eviction API refuses a pod while a `PodDisruptionBudget` allows no
//! disruption [k8s-eviction], and a pod that is evicted can stay `Pending` when no other node can
//! take it. For the second, only a volume bound to this node and the pod's required node
//! selector and node affinity are read, against the labels of the other nodes that take new
//! pods; taints and free resources are not.
//!
//! [k8s-eviction]: https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/

use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::api::core::v1::{
    Node, NodeSelectorRequirement, NodeSelectorTerm, PersistentVolume, Pod, PodSpec,
};
use zeabur_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use zeabur_kube::{ClusterError, ClusterExt as _};
use zeabur_model::adapters::selector;

use super::{bound_volumes, hostname, is_cordoned, kept_on, read_node};
use crate::cluster::optional;
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// What draining a node would meet now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DrainPreview {
    /// Pods whose eviction a `PodDisruptionBudget` refuses now.
    pub refused: Vec<RefusedPod>,
    /// Pods that can be evicted but cannot start on another node.
    pub stuck: Vec<StuckPod>,
    /// Reads the person was refused; the lists leave out what they would show.
    pub errors: Vec<Status>,
}

/// A pod a `PodDisruptionBudget` keeps on the node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RefusedPod {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod.
    pub name: String,
    /// The `PodDisruptionBudget` that selects it.
    pub budget: String,
    /// The budget's `status.disruptionsAllowed`.
    pub disruptions_allowed: i32,
}

/// A pod that no other node can take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StuckPod {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod.
    pub name: String,
    /// Why.
    pub reason: StuckReason,
}

/// Why no other node can take a pod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = DrainStuckReason)]
pub enum StuckReason {
    /// Its claim is bound to a PersistentVolume whose node affinity names only this node.
    #[serde(rename_all = "camelCase")]
    LocalVolume {
        /// The PersistentVolumeClaim.
        claim: String,
        /// The PersistentVolume.
        volume: String,
    },
    /// No other node that takes new pods matches its required node selector or node affinity.
    NodeSelector,
}

/// What draining the node would meet: pods a `PodDisruptionBudget` refuses to evict now, and pods
/// that no other node can take. Reads only; refused reads are in `errors`.
#[utoipa::path(get, path = "/api/v1/cluster/nodes/{node}/drain", tag = "cluster",
    operation_id = "previewNodeDrain",
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = DrainPreview),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn preview(
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<DrainPreview>, ApiError> {
    let node = read_node(cluster.as_ref(), &name).await?;
    let (pods, budgets, nodes) = futures_util::join!(
        cluster.node_pods(&name),
        cluster.list::<PodDisruptionBudget>(None),
        cluster.list::<Node>(None),
    );
    let mut errors = Vec::new();
    let failed = |what: &'static str| move |e: ClusterError| ApiError::from(e.into_problem(what));
    let pods = optional(pods, list_of::<Pod>(None), &mut errors)
        .map_err(failed("the node's pods"))?
        .unwrap_or_default();
    let pods: Vec<Pod> = pods.into_iter().filter(drained).collect();
    let budgets = optional(budgets, list_of::<PodDisruptionBudget>(None), &mut errors)
        .map_err(failed("the PodDisruptionBudgets"))?;
    let nodes = optional(nodes, list_of::<Node>(None), &mut errors)
        .map_err(failed("the cluster's nodes"))?;
    let volumes = if pods.iter().any(|p| !claims(p).is_empty()) {
        optional(
            bound_volumes(cluster.as_ref()).await,
            list_of::<PersistentVolume>(None),
            &mut errors,
        )
        .map_err(failed("the PersistentVolumes"))?
    } else {
        Some(BTreeMap::new())
    };
    let mut preview = judge(
        &node,
        &pods,
        budgets.as_deref(),
        nodes.as_deref(),
        volumes.as_ref(),
    );
    preview.errors = errors;
    Ok(Json(preview))
}

/// Whether `kubectl drain` evicts the pod: not a DaemonSet's, not a static pod's mirror, not
/// already being deleted.
fn drained(pod: &Pod) -> bool {
    let meta = &pod.metadata;
    let daemon = controller_of(meta).is_some_and(|o| o.kind == "DaemonSet");
    let mirror = meta
        .annotations
        .as_ref()
        .is_some_and(|a| a.contains_key("kubernetes.io/config.mirror"));
    !daemon && !mirror && meta.deletion_timestamp.is_none()
}

fn claims(pod: &Pod) -> Vec<&str> {
    pod.spec
        .iter()
        .flat_map(|s| s.volumes.iter().flatten())
        .filter_map(|v| Some(v.persistent_volume_claim.as_ref()?.claim_name.as_str()))
        .collect()
}

/// Sorts the pods on `node` into refused and stuck; a list that is `None` was not read, and the
/// check that needs it is left out.
fn judge(
    node: &Node,
    pods: &[Pod],
    budgets: Option<&[PodDisruptionBudget]>,
    nodes: Option<&[Node]>,
    volumes: Option<&BTreeMap<String, PersistentVolume>>,
) -> DrainPreview {
    let host = hostname(node);
    let others: Option<Vec<&Node>> = nodes.map(|nodes| {
        nodes
            .iter()
            .filter(|n| n.metadata.name != node.metadata.name && !is_cordoned(n))
            .collect()
    });
    let mut preview = DrainPreview::default();
    for pod in pods {
        let namespace = pod.metadata.namespace.clone().unwrap_or_default();
        let name = pod.metadata.name.clone().unwrap_or_default();
        if let Some((budget, disruptions_allowed)) = budgets.and_then(|b| refusing(pod, b)) {
            preview.refused.push(RefusedPod {
                namespace,
                name,
                budget,
                disruptions_allowed,
            });
            continue;
        }
        let local = volumes.and_then(|volumes| {
            claims(pod).into_iter().find_map(|claim| {
                let volume = volumes.get(&format!("{namespace}/{claim}"))?;
                kept_on(volume, &host).then(|| StuckReason::LocalVolume {
                    claim: claim.to_owned(),
                    volume: volume.metadata.name.clone().unwrap_or_default(),
                })
            })
        });
        let pinned = || {
            let spec = pod.spec.as_ref()?;
            let others = others.as_ref()?;
            (has_required_placement(spec) && !others.iter().any(|n| fits(spec, n)))
                .then_some(StuckReason::NodeSelector)
        };
        if let Some(reason) = local.or_else(pinned) {
            preview.stuck.push(StuckPod {
                namespace,
                name,
                reason,
            });
        }
    }
    preview
}

/// The `PodDisruptionBudget` that refuses evicting `pod` now, with its `disruptionsAllowed`. The
/// eviction API checks budgets only for a running pod; a budget with no selector selects nothing,
/// one with an empty selector every pod of its namespace [k8s-pdb].
///
/// [k8s-pdb]: https://kubernetes.io/docs/tasks/run-application/configure-pdb/#arbitrary-controllers-and-selectors
fn refusing(pod: &Pod, budgets: &[PodDisruptionBudget]) -> Option<(String, i32)> {
    let running = pod.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Running");
    if !running {
        return None;
    }
    let labels = pod.metadata.labels.clone().unwrap_or_default();
    budgets.iter().find_map(|budget| {
        if budget.metadata.namespace != pod.metadata.namespace {
            return None;
        }
        let selector = budget.spec.as_ref()?.selector.as_ref()?;
        let allowed = budget.status.as_ref().map_or(0, |s| s.disruptions_allowed);
        (selector::matches(selector, &labels) && allowed < 1)
            .then(|| (budget.metadata.name.clone().unwrap_or_default(), allowed))
    })
}

fn required_terms(spec: &PodSpec) -> Option<&[NodeSelectorTerm]> {
    let required = spec
        .affinity
        .as_ref()?
        .node_affinity
        .as_ref()?
        .required_during_scheduling_ignored_during_execution
        .as_ref()?;
    Some(&required.node_selector_terms)
}

fn has_required_placement(spec: &PodSpec) -> bool {
    spec.node_selector.as_ref().is_some_and(|s| !s.is_empty()) || required_terms(spec).is_some()
}

/// Whether `node` matches the pod's `nodeSelector` and required node affinity: every selector
/// label, and any one of the terms [k8s-affinity].
///
/// [k8s-affinity]: https://kubernetes.io/docs/concepts/scheduling-eviction/assign-pod-node/#node-affinity
fn fits(spec: &PodSpec, node: &Node) -> bool {
    let empty = BTreeMap::new();
    let labels = node.metadata.labels.as_ref().unwrap_or(&empty);
    let name = node.metadata.name.as_deref().unwrap_or_default();
    let selected = spec
        .node_selector
        .iter()
        .flatten()
        .all(|(k, v)| labels.get(k) == Some(v));
    let affine = required_terms(spec)
        .is_none_or(|terms| terms.iter().any(|term| term_matches(term, labels, name)));
    selected && affine
}

/// A term matches when it has a requirement and meets every one; an empty term matches no node.
fn term_matches(term: &NodeSelectorTerm, labels: &BTreeMap<String, String>, name: &str) -> bool {
    let expressions = term.match_expressions.as_deref().unwrap_or_default();
    let fields = term.match_fields.as_deref().unwrap_or_default();
    if expressions.is_empty() && fields.is_empty() {
        return false;
    }
    expressions
        .iter()
        .all(|r| requirement_matches(r, labels.get(&r.key).map(String::as_str)))
        && fields
            .iter()
            .all(|r| r.key == "metadata.name" && requirement_matches(r, Some(name)))
}

fn requirement_matches(requirement: &NodeSelectorRequirement, value: Option<&str>) -> bool {
    let values = requirement.values.as_deref().unwrap_or_default();
    let number = |v: Option<&str>| v.and_then(|v| v.parse::<i64>().ok());
    match requirement.operator.as_str() {
        "In" => value.is_some_and(|v| values.iter().any(|x| x == v)),
        "NotIn" => value.is_none_or(|v| values.iter().all(|x| x != v)),
        "Exists" => value.is_some(),
        "DoesNotExist" => value.is_none(),
        "Gt" | "Lt" => match (number(value), number(values.first().map(String::as_str))) {
            (Some(v), Some(bound)) if requirement.operator == "Gt" => v > bound,
            (Some(v), Some(bound)) => v < bound,
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn node(name: &str, labels: serde_json::Value) -> Node {
        let mut labels = labels;
        labels["kubernetes.io/hostname"] = json!(name);
        serde_json::from_value(json!({"metadata": {"name": name, "labels": labels}})).unwrap()
    }

    fn pod(name: &str, spec: &serde_json::Value) -> Pod {
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "shop", "labels": {"app": name}},
            "spec": spec,
            "status": {"phase": "Running"}
        }))
        .unwrap()
    }

    fn plain(name: &str) -> Pod {
        pod(name, &json!({"nodeName": "vps-3", "containers": []}))
    }

    fn budget(name: &str, app: &str, allowed: i32) -> PodDisruptionBudget {
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"minAvailable": 1, "selector": {"matchLabels": {"app": app}}},
            "status": {"disruptionsAllowed": allowed, "currentHealthy": 1,
                       "desiredHealthy": 1, "expectedPods": 1}
        }))
        .unwrap()
    }

    fn nodes() -> Vec<Node> {
        vec![
            node("vps-1", json!({"disk": "hdd"})),
            node("vps-3", json!({"disk": "ssd"})),
        ]
    }

    fn preview(pods: &[Pod], budgets: Option<&[PodDisruptionBudget]>) -> DrainPreview {
        let nodes = nodes();
        judge(
            &nodes[1],
            pods,
            budgets,
            Some(&nodes),
            Some(&BTreeMap::new()),
        )
    }

    #[test]
    fn a_budget_that_allows_no_disruption_refuses_its_pod_and_no_other() {
        let budgets = [budget("db-budget", "db", 0), budget("web-budget", "web", 1)];
        let got = preview(&[plain("db"), plain("web"), plain("cache")], Some(&budgets));
        assert_eq!(
            got.refused,
            [RefusedPod {
                namespace: "shop".to_owned(),
                name: "db".to_owned(),
                budget: "db-budget".to_owned(),
                disruptions_allowed: 0,
            }]
        );
        assert_eq!(got.stuck, []);
    }

    #[test]
    fn a_pending_pod_is_not_refused_since_the_eviction_api_skips_its_budget() {
        let mut pending = plain("db");
        pending.status.as_mut().unwrap().phase = Some("Pending".to_owned());
        let got = preview(&[pending], Some(&[budget("db-budget", "db", 0)]));
        assert_eq!(got.refused, []);
    }

    #[test]
    fn a_pod_on_a_volume_only_this_node_has_can_be_evicted_but_is_stuck() {
        let db = pod(
            "db-0",
            &json!({"nodeName": "vps-3", "containers": [], "volumes": [
                {"name": "data", "persistentVolumeClaim": {"claimName": "data-db-0"}}]}),
        );
        let volume: PersistentVolume = serde_json::from_value(json!({
            "metadata": {"name": "pvc-1"},
            "spec": {"claimRef": {"namespace": "shop", "name": "data-db-0"},
                     "nodeAffinity": {"required": {"nodeSelectorTerms": [{"matchExpressions": [
                         {"key": "kubernetes.io/hostname", "operator": "In",
                          "values": ["vps-3"]}]}]}}}
        }))
        .unwrap();
        let volumes = BTreeMap::from([("shop/data-db-0".to_owned(), volume)]);
        let nodes = nodes();
        let got = judge(&nodes[1], &[db], Some(&[]), Some(&nodes), Some(&volumes));
        assert_eq!(got.refused, []);
        assert_eq!(
            got.stuck,
            [StuckPod {
                namespace: "shop".to_owned(),
                name: "db-0".to_owned(),
                reason: StuckReason::LocalVolume {
                    claim: "data-db-0".to_owned(),
                    volume: "pvc-1".to_owned(),
                },
            }]
        );
    }

    #[test]
    fn a_pod_whose_required_selector_only_this_node_matches_is_stuck() {
        let ssd = pod(
            "ssd",
            &json!({"nodeName": "vps-3", "containers": [], "nodeSelector": {"disk": "ssd"}}),
        );
        let affine = pod(
            "affine",
            &json!({"nodeName": "vps-3", "containers": [], "affinity": {"nodeAffinity": {
                "requiredDuringSchedulingIgnoredDuringExecution": {"nodeSelectorTerms": [
                    {"matchExpressions": [{"key": "disk", "operator": "In",
                                           "values": ["ssd"]}]}]}}}}),
        );
        let hdd = pod(
            "hdd",
            &json!({"nodeName": "vps-3", "containers": [], "nodeSelector": {"disk": "hdd"}}),
        );
        let got = preview(&[ssd, affine, hdd, plain("web")], Some(&[]));
        let stuck: Vec<_> = got.stuck.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(stuck, ["ssd", "affine"]);
        assert!(
            got.stuck
                .iter()
                .all(|p| p.reason == StuckReason::NodeSelector)
        );
    }

    #[test]
    fn a_cordoned_node_does_not_take_a_pod_its_labels_match() {
        let mut nodes = nodes();
        nodes[0] = node("vps-1", json!({"disk": "ssd"}));
        nodes[0].spec.get_or_insert_default().unschedulable = Some(true);
        let ssd = pod(
            "ssd",
            &json!({"nodeName": "vps-3", "containers": [], "nodeSelector": {"disk": "ssd"}}),
        );
        let got = judge(
            &nodes[1],
            &[ssd],
            Some(&[]),
            Some(&nodes),
            Some(&BTreeMap::new()),
        );
        assert_eq!(got.stuck.len(), 1);
    }

    #[test]
    fn a_list_not_read_leaves_its_check_out() {
        let nodes = nodes();
        let ssd = pod(
            "ssd",
            &json!({"nodeName": "vps-3", "containers": [], "nodeSelector": {"disk": "ssd"}}),
        );
        let got = judge(&nodes[1], &[ssd, plain("db")], None, None, None);
        assert_eq!(got, DrainPreview::default());
    }

    #[test]
    fn requirements_compare_numbers_for_gt_and_lt_and_names_for_fields() {
        let req = |op: &str, values: &[&str]| NodeSelectorRequirement {
            key: "k".to_owned(),
            operator: op.to_owned(),
            values: Some(values.iter().map(|v| (*v).to_owned()).collect()),
        };
        assert!(requirement_matches(&req("Gt", &["5"]), Some("10")));
        assert!(!requirement_matches(&req("Lt", &["5"]), Some("10")));
        assert!(!requirement_matches(&req("Gt", &["5"]), None));
        assert!(requirement_matches(&req("NotIn", &["a"]), None));
        let term: NodeSelectorTerm = serde_json::from_value(json!({"matchFields": [
            {"key": "metadata.name", "operator": "In", "values": ["vps-1"]}]}))
        .unwrap();
        assert!(term_matches(&term, &BTreeMap::new(), "vps-1"));
        assert!(!term_matches(&term, &BTreeMap::new(), "vps-3"));
        assert!(!term_matches(
            &NodeSelectorTerm::default(),
            &BTreeMap::new(),
            "vps-1"
        ));
    }
}
