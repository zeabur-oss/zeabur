//! What `kubectl drain` would meet on a node, read before the person runs it. Nothing is
//! changed.
//!
//! Different stops: the eviction API refuses a pod while a `PodDisruptionBudget` allows no
//! disruption [k8s-eviction], a pod that is evicted can stay `Pending` when no other node can
//! take it, and a service with no ready replica on another node stops until a new one is ready. For
//! the second, only a volume bound to this node and the pod's required node selector and node
//! affinity are read, against the labels of the other nodes that take new pods; taints and free
//! resources are not.
//!
//! [k8s-eviction]: https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::api::core::v1::{
    Node, NodeSelectorRequirement, NodeSelectorTerm, PersistentVolume, Pod, PodSpec,
};
use zeabur_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use zeabur_kube::{ClusterError, ClusterExt as _, ClusterPod};
use zeabur_model::adapters::selector;

use super::{bound_volumes, hostname, is_cordoned, kept_on, read_node};
use crate::cluster::node_services::{NodeWorkload, elsewhere};
use crate::cluster::{WIDE_LIMIT, optional};
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::views::PodScan;

/// What draining a node would do to the services on it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DrainPreview {
    /// Each service a drain would move, the ones it hurts first.
    pub services: Vec<DrainedService>,
    /// How much of the pods on the other nodes were read. Unless `complete`, no service has the
    /// `interrupted` effect, and whether it stops is not known.
    pub pod_scan: PodScan,
    /// Reads the person was refused; what they would show is left out.
    pub errors: Vec<Status>,
}

/// A service with pods that a drain evicts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DrainedService {
    /// What the pods run for.
    pub workload: NodeWorkload,
    /// Its pods on the node.
    pub pods: Vec<String>,
    /// What happens to it, worst first. Empty when its replicas on other nodes keep running.
    pub effects: Vec<DrainEffect>,
}

/// What a drain does to a service. An open set.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DrainEffect {
    /// A claim is bound to a PersistentVolume whose node affinity names only this node: the pod
    /// does not start until the node takes pods again.
    #[serde(rename_all = "camelCase")]
    LocalVolume {
        /// The PersistentVolumeClaim.
        claim: String,
        /// The PersistentVolume.
        volume: String,
    },
    /// No other node that takes new pods matches its required node selector or node affinity, or
    /// there is no such node.
    NoOtherNode,
    /// A `PodDisruptionBudget` refuses the eviction now, so the drain waits.
    #[serde(rename_all = "camelCase")]
    Held {
        /// The `PodDisruptionBudget`.
        budget: String,
        /// The budget's `status.disruptionsAllowed`.
        disruptions_allowed: i32,
    },
    /// Nothing controls the pod, so nothing creates it again. `kubectl drain` stops at it unless
    /// it gets `--force`.
    Unmanaged,
    /// No replica on another node is ready, so the service stops until a new one is.
    Interrupted,
}

/// What draining the node would do to each service on it: which one stops, waits or cannot start
/// elsewhere. Taints and free room are not checked. Reads only; refused reads are in `errors`.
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
    let (pods, everywhere, budgets, nodes) = futures_util::join!(
        cluster.node_pods(&name),
        cluster.cluster_pods(WIDE_LIMIT),
        cluster.list::<PodDisruptionBudget>(None),
        cluster.list::<Node>(None),
    );
    let mut errors = Vec::new();
    let failed = |what: &'static str| move |e: ClusterError| ApiError::from(e.into_problem(what));
    let pods = optional(pods, list_of::<Pod>(None), &mut errors)
        .map_err(failed("the node's pods"))?
        .unwrap_or_default();
    let pods: Vec<Pod> = pods.into_iter().filter(drained).collect();
    // The refusal is the same as the one of the node's pods, which `errors` has. A read that
    // stopped at its limit cannot say that a service has no replica elsewhere.
    let everywhere = everywhere.ok();
    let pod_scan = PodScan::of(everywhere.as_ref());
    let elsewhere = everywhere
        .filter(|everywhere| !everywhere.truncated)
        .map(|everywhere| elsewhere(&name, &everywhere.pods));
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
    let services = judge(
        &node,
        &pods,
        &Around {
            elsewhere,
            budgets,
            nodes,
            volumes,
        },
    )
    .map_err(failed("the node's pods"))?;
    Ok(Json(DrainPreview {
        services,
        pod_scan,
        errors,
    }))
}

/// Whether draining the node moves or stops the pod: not a DaemonSet's, not a static pod's mirror,
/// not already being deleted, and not finished.
fn drained(pod: &Pod) -> bool {
    let meta = &pod.metadata;
    let daemon = controller_of(meta).is_some_and(|o| o.kind == "DaemonSet");
    let mirror = meta
        .annotations
        .as_ref()
        .is_some_and(|a| a.contains_key("kubernetes.io/config.mirror"));
    let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
    let finished = matches!(phase, Some("Succeeded" | "Failed"));
    !daemon && !mirror && !finished && meta.deletion_timestamp.is_none()
}

fn claims(pod: &Pod) -> Vec<&str> {
    pod.spec
        .iter()
        .flat_map(|s| s.volumes.iter().flatten())
        .filter_map(|v| Some(v.persistent_volume_claim.as_ref()?.claim_name.as_str()))
        .collect()
}

/// What decides where a pod can go. A list that is `None` was not read, and the check that needs
/// it is left out.
#[derive(Default)]
struct Around {
    /// The ready replicas of each workload on the other nodes.
    elsewhere: Option<BTreeMap<NodeWorkload, u64>>,
    budgets: Option<Vec<PodDisruptionBudget>>,
    nodes: Option<Vec<Node>>,
    /// The PersistentVolumes by the claim bound to them, as `namespace/name`.
    volumes: Option<BTreeMap<String, PersistentVolume>>,
}

/// What draining `node` does to each service with one of `pods`.
fn judge(node: &Node, pods: &[Pod], around: &Around) -> Result<Vec<DrainedService>, ClusterError> {
    let mut services: BTreeMap<NodeWorkload, (Vec<String>, BTreeSet<DrainEffect>)> =
        BTreeMap::new();
    for pod in pods {
        let workload = NodeWorkload::of(&ClusterPod::of(pod)?);
        let alone = around
            .elsewhere
            .as_ref()
            .is_some_and(|counts| !counts.contains_key(&workload));
        let effects = effects(node, pod, alone, around);
        let (names, all) = services.entry(workload).or_default();
        names.push(pod.metadata.name.clone().unwrap_or_default());
        all.extend(effects);
    }
    let mut services: Vec<DrainedService> = services
        .into_iter()
        .map(|(workload, (pods, effects))| DrainedService {
            workload,
            pods,
            effects: effects.into_iter().collect(),
        })
        .collect();
    services.sort_by(|a, b| {
        let worst = |s: &DrainedService| s.effects.first().cloned();
        (worst(a).is_none(), worst(a)).cmp(&(worst(b).is_none(), worst(b)))
    });
    Ok(services)
}

/// What evicting `pod` from `node` does to its service. `alone` when the service has no ready
/// replica on another node.
fn effects(node: &Node, pod: &Pod, alone: bool, around: &Around) -> Vec<DrainEffect> {
    let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
    let host = hostname(node);
    let local = around.volumes.as_ref().and_then(|volumes| {
        claims(pod).into_iter().find_map(|claim| {
            let volume = volumes.get(&format!("{namespace}/{claim}"))?;
            kept_on(volume, &host).then(|| DrainEffect::LocalVolume {
                claim: claim.to_owned(),
                volume: volume.metadata.name.clone().unwrap_or_default(),
            })
        })
    });
    let nowhere = || {
        let others = around
            .nodes
            .as_ref()?
            .iter()
            .filter(|n| n.metadata.name != node.metadata.name && !is_cordoned(n));
        let spec = pod.spec.as_ref()?;
        (!others.into_iter().any(|n| fits(spec, n))).then_some(DrainEffect::NoOtherNode)
    };
    let stuck = local.or_else(nowhere);
    let held = around
        .budgets
        .as_ref()
        .and_then(|budgets| refusing(pod, budgets))
        .map(|(budget, disruptions_allowed)| DrainEffect::Held {
            budget,
            disruptions_allowed,
        });
    let last = if controller_of(&pod.metadata).is_none() {
        Some(DrainEffect::Unmanaged)
    } else {
        (alone && stuck.is_none()).then_some(DrainEffect::Interrupted)
    };
    [stuck, held, last].into_iter().flatten().collect()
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

    fn around(budgets: Vec<PodDisruptionBudget>) -> Around {
        Around {
            elsewhere: None,
            budgets: Some(budgets),
            nodes: Some(nodes()),
            volumes: Some(BTreeMap::new()),
        }
    }

    /// The effects on each service, by name.
    fn effects_on(pods: &[Pod], around: &Around) -> Vec<(String, Vec<DrainEffect>)> {
        judge(&nodes()[1], pods, around)
            .unwrap()
            .into_iter()
            .map(|s| (s.workload.name, s.effects))
            .collect()
    }

    fn owned(mut pod: Pod, set: &str) -> Pod {
        pod.metadata.owner_references = Some(vec![
            serde_json::from_value(json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
                "name": set, "uid": "u", "controller": true}))
            .unwrap(),
        ]);
        pod
    }

    fn held(budget: &str) -> DrainEffect {
        DrainEffect::Held {
            budget: budget.to_owned(),
            disruptions_allowed: 0,
        }
    }

    #[test]
    fn a_budget_that_allows_no_disruption_holds_its_pod_and_no_other() {
        let budgets = vec![budget("db-budget", "db", 0), budget("web-budget", "web", 1)];
        let pods = [owned(plain("web"), "web"), owned(plain("db"), "db")];
        assert_eq!(
            effects_on(&pods, &around(budgets)),
            [
                ("db".to_owned(), vec![held("db-budget")]),
                ("web".to_owned(), vec![])
            ]
        );
    }

    #[test]
    fn a_pending_pod_is_not_held_since_the_eviction_api_skips_its_budget() {
        let mut pending = owned(plain("db"), "db");
        pending.status.as_mut().unwrap().phase = Some("Pending".to_owned());
        assert_eq!(
            effects_on(&[pending], &around(vec![budget("db-budget", "db", 0)])),
            [("db".to_owned(), vec![])]
        );
    }

    #[test]
    fn a_service_on_a_volume_only_this_node_has_is_told_with_the_budget_that_holds_it() {
        let db = owned(
            pod(
                "db",
                &json!({"nodeName": "vps-3", "containers": [], "volumes": [
                    {"name": "data", "persistentVolumeClaim": {"claimName": "data-db-0"}}]}),
            ),
            "db",
        );
        let volume: PersistentVolume = serde_json::from_value(json!({
            "metadata": {"name": "pvc-1"},
            "spec": {"claimRef": {"namespace": "shop", "name": "data-db-0"},
                     "nodeAffinity": {"required": {"nodeSelectorTerms": [{"matchExpressions": [
                         {"key": "kubernetes.io/hostname", "operator": "In",
                          "values": ["vps-3"]}]}]}}}
        }))
        .unwrap();
        let around = Around {
            volumes: Some(BTreeMap::from([("shop/data-db-0".to_owned(), volume)])),
            elsewhere: Some(BTreeMap::new()),
            ..around(vec![budget("db-budget", "db", 0)])
        };
        let local = DrainEffect::LocalVolume {
            claim: "data-db-0".to_owned(),
            volume: "pvc-1".to_owned(),
        };
        assert_eq!(
            effects_on(&[db], &around),
            [("db".to_owned(), vec![local, held("db-budget")])]
        );
    }

    #[test]
    fn a_service_stops_when_every_replica_is_on_the_node() {
        let key = |name: &str| NodeWorkload {
            namespace: "shop".to_owned(),
            kind: "StatefulSet".to_owned(),
            name: name.to_owned(),
        };
        let around = Around {
            elsewhere: Some(BTreeMap::from([(key("web"), 1)])),
            ..around(Vec::new())
        };
        let pods = [
            owned(plain("web-0"), "web"),
            owned(plain("redis-0"), "redis"),
            owned(plain("redis-1"), "redis"),
        ];
        assert_eq!(
            effects_on(&pods, &around),
            [
                ("redis".to_owned(), vec![DrainEffect::Interrupted]),
                ("web".to_owned(), vec![])
            ]
        );
    }

    #[test]
    fn a_pod_nothing_controls_does_not_come_back() {
        assert_eq!(
            effects_on(&[plain("debug")], &around(Vec::new())),
            [("debug".to_owned(), vec![DrainEffect::Unmanaged])]
        );
    }

    #[test]
    fn a_pod_whose_required_selector_only_this_node_matches_has_no_other_node() {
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
        let pods = [
            owned(ssd, "ssd"),
            owned(affine, "affine"),
            owned(hdd, "hdd"),
            owned(plain("web"), "web"),
        ];
        let stuck: Vec<_> = effects_on(&pods, &around(Vec::new()))
            .into_iter()
            .filter(|(_, effects)| effects.contains(&DrainEffect::NoOtherNode))
            .map(|(name, _)| name)
            .collect();
        assert_eq!(stuck, ["affine", "ssd"]);
    }

    #[test]
    fn a_cordoned_node_takes_no_pod() {
        let mut all = nodes();
        all[0].spec.get_or_insert_default().unschedulable = Some(true);
        let around = Around {
            nodes: Some(all),
            ..around(Vec::new())
        };
        assert_eq!(
            effects_on(&[owned(plain("web"), "web")], &around),
            [("web".to_owned(), vec![DrainEffect::NoOtherNode])]
        );
    }

    #[test]
    fn a_list_not_read_leaves_its_check_out() {
        let ssd = pod(
            "ssd",
            &json!({"nodeName": "vps-3", "containers": [], "nodeSelector": {"disk": "ssd"}}),
        );
        assert_eq!(
            effects_on(&[owned(ssd, "ssd")], &Around::default()),
            [("ssd".to_owned(), vec![])]
        );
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
