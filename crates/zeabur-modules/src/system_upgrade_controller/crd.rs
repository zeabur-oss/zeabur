//! system-upgrade-controller's `upgrade.cattle.io/v1` `Plan`, with only the fields Zeabur reads
//! [suc-plan].
//!
//! The test checks the type against the CRD of the release the catalogue installs
//! (`fixtures/crds/system-upgrade-controller.yaml`).
//!
//! [suc-plan]: https://github.com/rancher/system-upgrade-controller/blob/v0.21.1/pkg/apis/upgrade.cattle.io/v1/types.go

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `Plan`: a target version for the cluster's nodes.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "upgrade.cattle.io",
    version = "v1",
    kind = "Plan",
    namespaced,
    status = "PlanStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct PlanSpec {
    /// The URL the controller resolves to the newest version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// A fixed target version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// What the controller says about a `Plan`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlanStatus {
    /// What the channel or `version` resolved to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// The nodes being upgraded now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applying: Vec<String>,
}
