//! A node's memory by who uses it: the system, Zeabur's components, the services, and what is
//! free.
//!
//! Every figure is metrics-server's working set, "meant only for autoscaling purposes"
//! [metrics-server]. A node's figure covers every process on it, pods included, so the system's
//! part (the operating system, the kubelet, the container runtime) is the node's figure less its
//! pods'. A pod in a project (a namespace labelled `zeabur.com/project`) counts as a service, any
//! other pod as a component. The four parts add up to the node's capacity, not its allocatable:
//! the system's part takes from what is reserved for it.
//!
//! Samples are taken at different moments, so the pods together can briefly be more than their
//! node; then the system's part is 0 and the pods' sum stands for the node's use. A pod
//! metrics-server has no sample for yet adds nothing, and its memory counts as the system's.
//!
//! [metrics-server]: https://github.com/kubernetes-sigs/metrics-server

use std::collections::{BTreeMap, BTreeSet};

use zeabur_kube::ClusterPod;
use zeabur_modules::metrics_server::PodUsage;

use super::capacity;
use crate::views::{MemorySplit, NodeView};

/// What the pods on each node use: `(components, services)` in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PodMemory {
    pub(crate) components: u64,
    pub(crate) services: u64,
}

/// Each node's pod memory, from the pods' samples placed by the pod list.
pub(crate) fn by_node(
    pods: &[ClusterPod],
    samples: &[PodUsage],
    projects: &BTreeSet<String>,
) -> BTreeMap<String, PodMemory> {
    let nodes: BTreeMap<(&str, &str), &str> = pods
        .iter()
        .filter_map(|p| {
            Some((
                (p.namespace.as_str(), p.name.as_str()),
                p.node_name.as_deref()?,
            ))
        })
        .collect();
    let mut sums: BTreeMap<String, PodMemory> = BTreeMap::new();
    for sample in samples {
        let Some(node) = nodes.get(&(sample.namespace.as_str(), sample.pod.as_str())) else {
            continue;
        };
        let bytes: u64 = sample
            .containers
            .iter()
            .map(|c| capacity::bytes(&c.memory).unwrap_or(0))
            .fold(0, u64::saturating_add);
        let sum = sums.entry((*node).to_owned()).or_default();
        if projects.contains(&sample.namespace) {
            sum.services = sum.services.saturating_add(bytes);
        } else {
            sum.components = sum.components.saturating_add(bytes);
        }
    }
    sums
}

/// The split of a node with `capacity` bytes that uses `used` bytes, its pods `pods`.
pub(crate) const fn split(capacity: u64, used: u64, pods: PodMemory) -> MemorySplit {
    let in_pods = pods.components.saturating_add(pods.services);
    let used = if used > in_pods { used } else { in_pods };
    MemorySplit {
        system_bytes: used - in_pods,
        components_bytes: pods.components,
        services_bytes: pods.services,
        free_bytes: capacity.saturating_sub(used),
    }
}

/// The split of `node`, once its usage is set; `None` without its usage or the pods' memory.
pub(crate) fn of(
    node: &NodeView,
    pods: Option<&BTreeMap<String, PodMemory>>,
) -> Option<MemorySplit> {
    let used = node.usage.as_ref()?.memory_bytes()?;
    let pods = pods?.get(&node.name).copied().unwrap_or_default();
    Some(split(node.capacity.memory_bytes().unwrap_or(0), used, pods))
}

#[cfg(test)]
mod tests {
    use zeabur_modules::metrics_server::ContainerUsage;

    use super::*;

    const GI: u64 = 1 << 30;

    fn pod(namespace: &str, name: &str, node: Option<&str>) -> ClusterPod {
        ClusterPod {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            node_name: node.map(str::to_owned),
            ..ClusterPod::default()
        }
    }

    fn sample(namespace: &str, name: &str, memory: &[&str]) -> PodUsage {
        PodUsage {
            namespace: namespace.to_owned(),
            pod: name.to_owned(),
            sampled_at: None,
            window: None,
            containers: memory
                .iter()
                .map(|m| ContainerUsage {
                    name: "c".to_owned(),
                    cpu: "1m".to_owned(),
                    memory: (*m).to_owned(),
                })
                .collect(),
        }
    }

    #[test]
    fn project_pods_are_services_and_other_pods_components_on_their_own_node() {
        let pods = [
            pod("shop", "web-1", Some("a")),
            pod("shop", "web-2", Some("b")),
            pod("kube-system", "coredns-1", Some("a")),
            pod("shop", "pending", None),
        ];
        let samples = [
            sample("shop", "web-1", &["1Gi", "512Mi"]),
            sample("shop", "web-2", &["1Gi"]),
            sample("kube-system", "coredns-1", &["256Mi"]),
            sample("shop", "gone", &["8Gi"]),
        ];
        let projects = BTreeSet::from(["shop".to_owned()]);
        let sums = by_node(&pods, &samples, &projects);
        assert_eq!(
            sums.get("a"),
            Some(&PodMemory {
                components: GI / 4,
                services: GI + GI / 2,
            })
        );
        assert_eq!(
            sums.get("b"),
            Some(&PodMemory {
                components: 0,
                services: GI,
            })
        );
        assert_eq!(sums.len(), 2);
    }

    #[test]
    fn the_four_parts_add_up_to_the_capacity() {
        let pods = PodMemory {
            components: GI,
            services: 2 * GI,
        };
        let parts = split(8 * GI, 4 * GI, pods);
        assert_eq!(
            parts,
            MemorySplit {
                system_bytes: GI,
                components_bytes: GI,
                services_bytes: 2 * GI,
                free_bytes: 4 * GI,
            }
        );
    }

    #[test]
    fn pods_sampled_above_their_node_leave_the_system_nothing() {
        let pods = PodMemory {
            components: GI,
            services: 3 * GI,
        };
        let parts = split(8 * GI, 3 * GI, pods);
        assert_eq!(parts.system_bytes, 0);
        assert_eq!(parts.free_bytes, 4 * GI);
    }
}
