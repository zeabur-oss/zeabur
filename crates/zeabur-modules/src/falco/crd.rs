//! The policy reports falcosidekick writes: `wgpolicyk8s.io/v1alpha2` `PolicyReport` and
//! `ClusterPolicyReport`, with only the fields Zeabur reads [wgpolicy-crd].
//!
//! Neither kind has a `spec`: the alerts are the top-level `results`, so [`Report`] is the whole
//! object. The two CRDs have the same schema. A field the reading needs is required. The test
//! checks the type against the CRDs the catalogue installs (`fixtures/crds/falco.yaml`).
//!
//! [wgpolicy-crd]: https://github.com/kubernetes-retired/wg-policy-prototypes/tree/ed0ca5a1c7788055074c7500915b76fc4518ed33/policy-report/crd

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A `PolicyReport` or `ClusterPolicyReport`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct Report {
    /// What the policy engines found. Several producers share a report; falcosidekick's results
    /// have the `source` `Falco`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<PolicyResult>,
}

/// One result of a report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct PolicyResult {
    /// The name of the policy.
    pub policy: String,
    /// The rule that fired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The engine's own sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// How serious the rule says it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    /// The engine that wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What the engine adds, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<BTreeMap<String, String>>,
    /// The resources it concerns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Vec<Resource>>,
    /// When it was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<Timestamp>,
}

/// The severities of the CRD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// Critical, Alert or Emergency.
    Critical,
    /// Error.
    High,
    /// Warning.
    Medium,
    /// Notice.
    Low,
    /// Debug or Informational.
    Info,
    /// Another severity.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A resource a result concerns.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Resource {
    /// Its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A result's time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Timestamp {
    /// The nanoseconds within the second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nanos: Option<i32>,
    /// The seconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}
