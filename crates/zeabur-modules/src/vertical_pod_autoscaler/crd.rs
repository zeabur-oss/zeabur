//! The Vertical Pod Autoscaler's `autoscaling.k8s.io/v1` `VerticalPodAutoscaler`, with only the
//! fields Zeabur writes and reads [vpa].
//!
//! A field the reading needs is required, so an object without it does not read. The test checks
//! the type against the CRD of the chart release the catalogue installs
//! (`fixtures/crds/vertical-pod-autoscaler.yaml`).
//!
//! [vpa]: https://github.com/kubernetes/autoscaler/tree/master/vertical-pod-autoscaler

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `VerticalPodAutoscaler`: which workload's pods the recommender measures, and whether anything
/// applies its suggestions.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "autoscaling.k8s.io",
    version = "v1",
    kind = "VerticalPodAutoscaler",
    namespaced,
    status = "VerticalPodAutoscalerStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct VerticalPodAutoscalerSpec {
    /// The workload whose pods it measures.
    pub target_ref: TargetRef,
    /// Whether its suggestions are applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_policy: Option<UpdatePolicy>,
}

/// The workload a `VerticalPodAutoscaler` measures.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TargetRef {
    /// Its `apiVersion`, such as `apps/v1`; the CRD lets it be left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_version: Option<String>,
    /// Its kind, such as `Deployment`.
    pub kind: String,
    /// Its name.
    pub name: String,
}

/// How the suggestions are applied.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePolicy {
    /// When pods get the suggested resources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_mode: Option<UpdateMode>,
}

/// When pods get the suggested resources. The set may grow.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum UpdateMode {
    /// Never: the recommender only writes its suggestions in the status.
    Off,
    /// When a pod is created.
    Initial,
    /// By evicting pods.
    Recreate,
    /// In place where it can, otherwise by evicting pods.
    InPlaceOrRecreate,
    /// In place only.
    InPlace,
    /// Deprecated; the same as `Recreate`.
    Auto,
    /// Another mode, kept as it was written.
    #[serde(untagged)]
    #[schemars(skip)]
    Other(String),
}

/// What the recommender says.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
pub struct VerticalPodAutoscalerStatus {
    /// Its newest suggestion; none until it has measured the pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation: Option<Recommendation>,
}

/// A suggestion for each container.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    /// One per container the recommender measured.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub container_recommendations: Vec<ContainerRecommendation>,
}

/// The suggested requests of one container.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContainerRecommendation {
    /// The container.
    pub container_name: String,
    /// The suggested request of each resource, such as `cpu` and `memory`.
    pub target: BTreeMap<String, Quantity>,
}
