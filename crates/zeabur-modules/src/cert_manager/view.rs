//! The fields Zeabur reads of cert-manager's `cert-manager.io/v1` `ClusterIssuer`, as of
//! cert-manager v1.21.3 (`deploy/crds/cert-manager.io_clusterissuers.yaml` of
//! <https://github.com/cert-manager/cert-manager/tree/v1.21.3>).
//!
//! A newer cert-manager may add fields and DNS-01 providers, which the view keeps by name; a
//! field of another shape is a gap (see [`zeabur_model::ViewGap`]).

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use zeabur_model::Field;

/// `ClusterIssuer`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Issuer {
    pub spec: Option<Spec>,
    pub status: Option<Status>,
}

/// `spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Spec {
    /// `spec.acme`.
    pub acme: Field<Acme>,
}

/// `spec.acme`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Acme {
    /// `spec.acme.server`.
    pub server: Field<String>,
    /// `spec.acme.solvers`.
    pub solvers: Field<Vec<Solver>>,
}

/// An entry of `spec.acme.solvers`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Solver {
    /// `spec.acme.solvers[].http01`, as written.
    pub http01: Field<Value>,
    /// `spec.acme.solvers[].dns01`: one entry per provider the solver sets, plus
    /// `cnameStrategy`.
    pub dns01: Field<BTreeMap<String, Value>>,
}

/// `status`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Status {
    /// `status.conditions`.
    pub conditions: Field<Vec<Condition>>,
}

/// An entry of `status.conditions`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Condition {
    pub r#type: Field<String>,
    pub status: Field<String>,
    pub message: Field<String>,
}
