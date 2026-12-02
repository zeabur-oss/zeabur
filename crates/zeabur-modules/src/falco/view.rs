//! The fields Zeabur reads of the policy reports falcosidekick writes: `wgpolicyk8s.io/v1alpha2`
//! `PolicyReport` and `ClusterPolicyReport`, as of the `PolicyReport` CRD at commit
//! `ed0ca5a1c7788055074c7500915b76fc4518ed33` of
//! <https://github.com/kubernetes-retired/wg-policy-prototypes> (`policy-report/crd`). The
//! `ClusterPolicyReport` CRD has the same schema.
//!
//! Neither kind has a `spec`: the alerts are the top-level `results`. A result that does not read
//! as an object is a gap, and the other results still read.

use std::collections::BTreeMap;

use serde::Deserialize;
use zeabur_model::Field;

/// `PolicyReport` or `ClusterPolicyReport`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Report {
    /// `results`.
    pub results: Field<Vec<Field<Result>>>,
}

/// An entry of `results`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Result {
    /// `results[].message`.
    pub message: Field<String>,
    /// `results[].policy`.
    pub policy: Field<String>,
    /// `results[].properties`.
    pub properties: Field<BTreeMap<String, String>>,
    /// `results[].resources`.
    pub resources: Field<Vec<Resource>>,
    /// `results[].rule`.
    pub rule: Field<String>,
    /// `results[].severity`.
    pub severity: Field<String>,
    /// `results[].source`.
    pub source: Field<String>,
    /// `results[].timestamp`.
    pub timestamp: Field<Timestamp>,
}

/// An entry of `results[].resources`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Resource {
    pub kind: Option<String>,
    pub name: Option<String>,
}

/// `results[].timestamp`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Timestamp {
    pub nanos: Option<i32>,
    pub seconds: Option<i64>,
}
