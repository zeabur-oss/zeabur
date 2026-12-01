//! metrics-server: what each node and pod uses now, from the `metrics.k8s.io` API
//! [metrics-server].
//!
//! Usage is approximate, "meant only for autoscaling purposes" [metrics-server]; Zeabur shows it
//! beside requests, never instead of them. Any other provider of `metrics.k8s.io` (a Prometheus
//! adapter) serves the same API and is read the same way: upstream's "resource metrics pipeline"
//! [k8s-resource-metrics], the API both nodes and pods come from.
//!
//! Memory is the working set, the figure the kubelet acts on for eviction and that an
//! out-of-memory kill is measured against [ms-faq]. A pod's list leaves out pods metrics-server
//! has no sample for yet: one that started within its last two scrapes, or one not running
//! [ms-pod-storage]. The interface says "no sample yet" for those instead of a zero.
//!
//! [metrics-server]: https://github.com/kubernetes-sigs/metrics-server
//! [k8s-resource-metrics]: https://kubernetes.io/docs/tasks/debug/debug-cluster/resource-metrics-pipeline/
//! [ms-faq]: https://github.com/kubernetes-sigs/metrics-server/blob/master/FAQ.md
//! [ms-pod-storage]: https://github.com/kubernetes-sigs/metrics-server/blob/master/pkg/storage/pod.go

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{Module, Read};

/// `metrics.k8s.io/v1beta1` `NodeMetrics`, as `k8s.io/metrics` defines it [metrics-types].
///
/// The API is aggregated, with no CRD to generate from, so the fields Zeabur reads are written
/// out here.
///
/// [metrics-types]: https://github.com/kubernetes/metrics/blob/v0.34.0/pkg/apis/metrics/v1beta1/types.go
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeMetrics {
    /// The node's name.
    #[serde(default)]
    pub metadata: ObjectMeta,
    /// What the node uses, by resource name.
    #[serde(default)]
    pub usage: BTreeMap<String, Quantity>,
}

/// `metrics.k8s.io/v1beta1` `PodMetrics` [metrics-types].
///
/// [metrics-types]: https://github.com/kubernetes/metrics/blob/v0.34.0/pkg/apis/metrics/v1beta1/types.go
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PodMetrics {
    /// The pod's name and namespace.
    #[serde(default)]
    pub metadata: ObjectMeta,
    /// When the sample was taken.
    #[serde(default)]
    pub timestamp: Option<Time>,
    /// The window CPU was averaged over.
    #[serde(default)]
    pub window: Option<String>,
    /// What each container uses.
    #[serde(default)]
    pub containers: Vec<ContainerMetrics>,
}

/// One container of a [`PodMetrics`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ContainerMetrics {
    /// The container's name.
    #[serde(default)]
    pub name: String,
    /// What the container uses, by resource name.
    #[serde(default)]
    pub usage: BTreeMap<String, Quantity>,
}

plain_resource!(
    NodeMetrics,
    "metrics.k8s.io",
    "v1beta1",
    "NodeMetrics",
    "nodes",
    kube::core::ClusterResourceScope
);
plain_resource!(
    PodMetrics,
    "metrics.k8s.io",
    "v1beta1",
    "PodMetrics",
    "pods",
    kube::core::NamespaceResourceScope
);

fn quantity(usage: &BTreeMap<String, Quantity>, resource: &str) -> String {
    usage
        .get(resource)
        .map_or_else(String::new, |q| q.0.clone())
}

/// The module.
pub static MODULE: Module = Module {
    id: "metrics-server",
    component: Some("metrics-server"),
    capability: "metrics",
    reads: &[NODE_METRICS, POD_METRICS],
    http: &[],
};

/// `metrics.k8s.io/v1beta1` `NodeMetrics`, cluster-wide.
pub const NODE_METRICS: Read = Read {
    group: "metrics.k8s.io",
    version: "v1beta1",
    resource: "nodes",
    kind: "NodeMetrics",
};

/// `metrics.k8s.io/v1beta1` `PodMetrics`, read in one namespace or cluster-wide.
pub const POD_METRICS: Read = Read {
    group: "metrics.k8s.io",
    version: "v1beta1",
    resource: "pods",
    kind: "PodMetrics",
};

/// What one node uses, as metrics-server last measured it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NodeUsage {
    /// The node.
    pub node: String,
    /// CPU, as a quantity (`480m`, `250000000n`).
    pub cpu: String,
    /// Memory (the working set), as a quantity (`1234Mi`).
    pub memory: String,
}

/// Each node's usage from its `NodeMetrics` object.
#[must_use]
pub fn node_usage(objects: &[NodeMetrics]) -> Vec<NodeUsage> {
    objects
        .iter()
        .map(|object| NodeUsage {
            node: object.metadata.name.clone().unwrap_or_default(),
            cpu: quantity(&object.usage, "cpu"),
            memory: quantity(&object.usage, "memory"),
        })
        .collect()
}

/// What one container uses, as quantities.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContainerUsage {
    /// The container.
    pub name: String,
    /// CPU (`3m`, `1234567n`).
    pub cpu: String,
    /// Memory, the working set (`12345Ki`).
    pub memory: String,
}

/// What one pod uses, as metrics-server last measured it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PodUsage {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod.
    pub pod: String,
    /// When the sample was taken.
    pub sampled_at: Option<Timestamp>,
    /// The window CPU was averaged over (`15s`, `1m0.5s`).
    pub window: Option<String>,
    /// Its containers.
    pub containers: Vec<ContainerUsage>,
}

/// Each pod's usage from its `PodMetrics` object, by namespace and name.
#[must_use]
pub fn pod_usage(objects: &[PodMetrics]) -> Vec<PodUsage> {
    let mut pods: Vec<PodUsage> = objects
        .iter()
        .map(|object| PodUsage {
            namespace: object.metadata.namespace.clone().unwrap_or_default(),
            pod: object.metadata.name.clone().unwrap_or_default(),
            sampled_at: object.timestamp.as_ref().map(|t| t.0),
            window: object.window.clone().filter(|w| !w.is_empty()),
            containers: object
                .containers
                .iter()
                .map(|container| ContainerUsage {
                    name: container.name.clone(),
                    cpu: quantity(&container.usage, "cpu"),
                    memory: quantity(&container.usage, "memory"),
                })
                .collect(),
        })
        .collect();
    pods.sort_by(|a, b| (&a.namespace, &a.pod).cmp(&(&b.namespace, &b.pod)));
    pods
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object<K: serde::de::DeserializeOwned>(value: serde_json::Value) -> K {
        serde_json::from_value(value).unwrap()
    }

    /// A `PodMetrics` as metrics-server v0.8 serves it (nanocores, kibibytes), and one with a
    /// container left out of its answer.
    #[test]
    fn pod_metrics_give_each_containers_usage() {
        let pods = pod_usage(&[
            object(serde_json::json!({
                "apiVersion": "metrics.k8s.io/v1beta1", "kind": "PodMetrics",
                "metadata": {"name": "web-2", "namespace": "shop"},
                "timestamp": "2026-10-16T08:00:00Z", "window": "15.012s",
                "containers": [
                    {"name": "web", "usage": {"cpu": "1234567n", "memory": "20480Ki"}},
                    {"name": "proxy", "usage": {"cpu": "0", "memory": "4Mi"}}
                ]
            })),
            object(serde_json::json!({
                "apiVersion": "metrics.k8s.io/v1beta1", "kind": "PodMetrics",
                "metadata": {"name": "web-1", "namespace": "shop"},
                "timestamp": "2026-10-16T08:00:01Z", "window": "15s", "containers": []
            })),
        ]);
        assert_eq!(pods.len(), 2);
        assert_eq!(pods[0].pod, "web-1");
        assert_eq!(pods[0].namespace, "shop");
        assert_eq!(pods[0].containers, []);
        assert_eq!(pods[1].window.as_deref(), Some("15.012s"));
        assert_eq!(
            pods[1].containers[0],
            ContainerUsage {
                name: "web".to_owned(),
                cpu: "1234567n".to_owned(),
                memory: "20480Ki".to_owned(),
            }
        );
    }
}
