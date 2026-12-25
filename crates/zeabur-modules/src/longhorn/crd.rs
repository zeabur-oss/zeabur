//! Longhorn's `longhorn.io/v1beta2` `Volume` and `Replica`, with only the fields Zeabur reads
//! [lh-volume] [lh-replica].
//!
//! The test checks the types against the CRDs of the chart release the catalogue installs
//! (`fixtures/crds/longhorn.yaml`).
//!
//! [lh-volume]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/k8s/pkg/apis/longhorn/v1beta2/volume.go
//! [lh-replica]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/k8s/pkg/apis/longhorn/v1beta2/replica.go

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// `Volume`: one Longhorn volume, the disk behind a PersistentVolume.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "longhorn.io",
    version = "v1beta2",
    kind = "Volume",
    namespaced,
    status = "VolumeStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct VolumeSpec {
    /// How many copies of the data Longhorn keeps, each on another node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number_of_replicas: Option<i64>,
}

/// What Longhorn says about a volume.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeStatus {
    /// `attached`, `detached`, `attaching`, `detaching`, `creating` or `deleting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Whether enough copies are healthy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robustness: Option<Robustness>,
}

/// `status.robustness` of a volume.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "camelCase")]
#[schema(as = LonghornRobustness)]
pub enum Robustness {
    /// As many healthy copies as `numberOfReplicas`.
    Healthy,
    /// At least one healthy copy, fewer than `numberOfReplicas`.
    Degraded,
    /// No healthy copy: the volume cannot be attached.
    Faulted,
    /// Not known, such as for a detached volume.
    #[default]
    #[serde(other)]
    Unknown,
}

/// `Replica`: one copy of a volume's data, on one node.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "longhorn.io",
    version = "v1beta2",
    kind = "Replica",
    namespaced
)]
#[serde(rename_all = "camelCase")]
pub struct ReplicaSpec {
    /// Set when the copy becomes usable after it is made or rebuilt; cleared before a rebuild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub healthy_at: Option<String>,
    /// Set when the copy fails; cleared before a rebuild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<String>,
    /// The copy is one of the volume's current copies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// The node that holds the copy.
    #[serde(default, rename = "nodeID", skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}
