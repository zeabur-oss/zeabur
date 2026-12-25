//! The VictoriaMetrics operator's `operator.victoriametrics.com/v1beta1` `VMProbe`, with only the
//! fields Zeabur writes and reads [vmprobe].
//!
//! The chart installs the CRD with an open `spec`, so the test checks the status only
//! (`fixtures/crds/victoria-metrics-operator.yaml`).
//!
//! [vmprobe]: https://github.com/VictoriaMetrics/operator/blob/v0.75.2/api/operator/v1beta1/vmprobe_types.go

use std::collections::BTreeMap;

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `VMProbe`: which targets VictoriaMetrics asks a prober about, and how often.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "operator.victoriametrics.com",
    version = "v1beta1",
    kind = "VMProbe",
    namespaced,
    status = "VmProbeStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct VmProbeSpec {
    /// The `job` label of its series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_name: Option<String>,
    /// The prober's module, such as `http_2xx`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The time between two checks, such as `60s`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
    /// The prober.
    pub vm_prober_spec: VmProberSpec,
    /// What it checks.
    #[serde(default)]
    pub targets: VmProbeTargets,
}

/// Where the prober answers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VmProberSpec {
    /// Its `host:port`.
    pub url: String,
}

/// What a probe checks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VmProbeTargets {
    /// Targets by address.
    #[serde(default, rename = "static", skip_serializing_if = "Option::is_none")]
    pub fixed: Option<VmProbeStaticTargets>,
}

/// Targets by address.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VmProbeStaticTargets {
    /// The addresses.
    #[serde(default)]
    pub targets: Vec<String>,
    /// Labels for the targets' series.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
}

/// What the operator says about a probe.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VmProbeStatus {
    /// `operational` or `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_status: Option<String>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
