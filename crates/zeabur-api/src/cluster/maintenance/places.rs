//! Whether another node takes a pod that leaves its node: the one answer behind the preview of a
//! drain and the plan of a reservation.
//!
//! A node takes a pod when it is ready and not cordoned, the pod tolerates its taints, and it
//! matches the pod's node selector and required node affinity and that of the pod's volumes. Free
//! room is not checked.

use std::collections::BTreeMap;

use zeabur_kube::k8s_openapi::api::core::v1::{Node, PersistentVolume, Pod, PodSpec};
use zeabur_kube::{Cluster, ClusterError};
use zeabur_model::node_match::{selector_matches, usable_on};
use zeabur_model::tolerations::tolerated;

use super::{bound_volumes, hostname, is_cordoned, is_ready, kept_on};

/// Why a pod does not start on another node.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::cluster) enum Stuck {
    /// Its claim is bound to a volume that only its own node has.
    LocalVolume { claim: String, volume: String },
    /// No other node takes it now.
    NoOtherNode,
    /// The nodes or the volumes were not read, so it is not known.
    NotChecked,
}

/// Where the pods of one node can go. A list that is `None` was not read.
#[derive(Default)]
pub(in crate::cluster) struct Places {
    host: String,
    others: Option<Vec<Node>>,
    /// The PersistentVolumes by the claim bound to them, as `namespace/name`.
    volumes: Option<BTreeMap<String, PersistentVolume>>,
}

impl Places {
    pub(in crate::cluster) fn of(
        node: &Node,
        nodes: Option<Vec<Node>>,
        volumes: Option<BTreeMap<String, PersistentVolume>>,
    ) -> Self {
        let others = nodes.map(|mut nodes| {
            nodes.retain(|n| {
                n.metadata.name != node.metadata.name && is_ready(n) && !is_cordoned(n)
            });
            nodes
        });
        Self {
            host: hostname(node),
            others,
            volumes,
        }
    }

    /// Why `pod` does not start on another node; `None` when one takes it.
    pub(in crate::cluster) fn stuck(&self, pod: &Pod) -> Option<Stuck> {
        let bound: Vec<(&str, &PersistentVolume)> = claims(pod)
            .filter_map(|claim| {
                let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
                let volumes = self.volumes.as_ref()?;
                Some((claim, volumes.get(&format!("{namespace}/{claim}"))?))
            })
            .collect();
        let local = bound.iter().find(|(_, v)| kept_on(v, &self.host));
        if let Some((claim, volume)) = local {
            return Some(Stuck::LocalVolume {
                claim: (*claim).to_owned(),
                volume: volume.metadata.name.clone().unwrap_or_default(),
            });
        }
        let Some(others) = &self.others else {
            return Some(Stuck::NotChecked);
        };
        let spec = pod.spec.as_ref()?;
        let takes = |n: &Node| fits(spec, n) && bound.iter().all(|(_, v)| usable_on(v, n));
        if !others.iter().any(takes) {
            return Some(Stuck::NoOtherNode);
        }
        (self.volumes.is_none() && claims(pod).next().is_some()).then_some(Stuck::NotChecked)
    }
}

/// The volumes behind the claims of `pods`, listed only when there is a claim.
pub(in crate::cluster) async fn volumes_of(
    cluster: &dyn Cluster,
    pods: &[Pod],
) -> Result<BTreeMap<String, PersistentVolume>, ClusterError> {
    if pods.iter().any(|pod| claims(pod).next().is_some()) {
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

/// Whether `node` matches the pod's `nodeSelector` and required node affinity, and the pod
/// tolerates the node's taints.
fn fits(spec: &PodSpec, node: &Node) -> bool {
    let empty = BTreeMap::new();
    let labels = node.metadata.labels.as_ref().unwrap_or(&empty);
    let name = node.metadata.name.as_deref().unwrap_or_default();
    let selected = spec
        .node_selector
        .iter()
        .flatten()
        .all(|(k, v)| labels.get(k) == Some(v));
    let required = spec
        .affinity
        .as_ref()
        .and_then(|a| a.node_affinity.as_ref())
        .and_then(|a| {
            a.required_during_scheduling_ignored_during_execution
                .as_ref()
        });
    let tolerations = spec.tolerations.as_deref().unwrap_or_default();
    let mut taints = node.spec.iter().flat_map(|s| s.taints.iter().flatten());
    selected
        && required.is_none_or(|selector| selector_matches(selector, labels, name))
        && taints.all(|t| t.effect == "PreferNoSchedule" || tolerated(tolerations, t))
}
