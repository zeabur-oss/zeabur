//! KEDA's `keda.sh/v1alpha1` `ScaledObject`, with only the fields Zeabur writes and reads
//! [scaledobject].
//!
//! The test checks the type against the CRD of the chart release the catalogue installs
//! (`fixtures/crds/keda.yaml`).
//!
//! [scaledobject]: https://keda.sh/docs/2.21/reference/scaledobject-spec/

use std::collections::BTreeMap;

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// `ScaledObject`: how many replicas a workload may have, and what asks for more.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "keda.sh",
    version = "v1alpha1",
    kind = "ScaledObject",
    namespaced,
    status = "ScaledObjectStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct ScaledObjectSpec {
    /// The workload it scales.
    pub scale_target_ref: ScaleTarget,
    /// The replicas while no trigger is active, when they are not `min_replica_count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_replica_count: Option<i32>,
    /// The fewest replicas; 0 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_replica_count: Option<i32>,
    /// The most replicas; 100 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_replica_count: Option<i32>,
    /// What asks for replicas; the one that asks for the most decides.
    pub triggers: Vec<ScaleTrigger>,
    /// How the triggers are used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<Advanced>,
}

impl ScaledObject {
    /// Whether a formula makes one metric of all the triggers.
    #[must_use]
    pub fn has_formula(&self) -> bool {
        let advanced = self.spec.advanced.as_ref();
        advanced
            .and_then(|a| a.scaling_modifiers.as_ref()?.formula.as_deref())
            .is_some_and(|formula| !formula.is_empty())
    }

    /// The condition `type_` of the status.
    #[must_use]
    pub fn condition(&self, type_: &str) -> Option<&ScaledObjectCondition> {
        let mut conditions = self.status.iter().flat_map(|status| &status.conditions);
        conditions.find(|c| c.type_ == type_)
    }

    /// Whether the condition `type_` is `True`.
    #[must_use]
    pub fn holds(&self, type_: &str) -> bool {
        self.condition(type_).is_some_and(|c| c.status == "True")
    }
}

/// `spec.advanced`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Advanced {
    /// One metric in place of the triggers' own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaling_modifiers: Option<ScalingModifiers>,
}

/// `spec.advanced.scalingModifiers`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ScalingModifiers {
    /// The formula over the triggers' names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
}

/// The workload a `ScaledObject` scales.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScaleTarget {
    /// Its `apiVersion`; `apps/v1` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_version: Option<String>,
    /// Its kind; `Deployment` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its name.
    pub name: String,
}

/// One trigger, whole, so that writing it back loses nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScaleTrigger {
    /// The scaler: `cron`, `cpu`, `rabbitmq`, ….
    #[serde(rename = "type")]
    pub type_: String,
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The scaler's settings.
    pub metadata: BTreeMap<String, String>,
    /// Where its credentials are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authentication_ref: Option<TriggerAuthenticationRef>,
    /// `Utilization`, `AverageValue` or `Value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric_type: Option<String>,
    /// Whether the metric is read once for each polling interval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_cached_metrics: Option<bool>,
}

/// The `TriggerAuthentication` or `ClusterTriggerAuthentication` of a trigger.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
pub struct TriggerAuthenticationRef {
    /// Its kind; `TriggerAuthentication` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its name.
    pub name: String,
}

/// What the operator says about a `ScaledObject`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct ScaledObjectStatus {
    /// `Ready`, `Active`, `Fallback` and `Paused`.
    #[serde(default)]
    pub conditions: Vec<ScaledObjectCondition>,
}

/// One condition. The operator writes no transition time.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ScaledObjectCondition {
    /// Its type.
    #[serde(rename = "type")]
    pub type_: String,
    /// `True`, `False` or `Unknown`.
    pub status: String,
    /// Why, for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
