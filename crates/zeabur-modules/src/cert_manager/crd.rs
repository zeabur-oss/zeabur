//! cert-manager's `cert-manager.io/v1` `ClusterIssuer`, with only the fields Zeabur reads
//! [cm-api].
//!
//! A field the reading needs is required, so an object without it does not read. The test checks
//! the type against the CRD of the chart release the catalogue installs
//! (`fixtures/crds/cert-manager.yaml`).
//!
//! [cm-api]: https://github.com/cert-manager/cert-manager/blob/v1.21.3/deploy/crds/cert-manager.io_clusterissuers.yaml

use std::collections::BTreeMap;

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[expect(
    clippy::disallowed_types,
    reason = "the solver config is shown as written; only its presence is read"
)]
type SolverConfig = serde_json::Value;

/// `ClusterIssuer`: where cert-manager gets certificates from, for every namespace.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "cert-manager.io",
    version = "v1",
    kind = "ClusterIssuer",
    status = "ClusterIssuerStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct ClusterIssuerSpec {
    /// An ACME server and how it checks a domain. A CA, Vault or self-signed issuer has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acme: Option<Acme>,
}

/// An ACME issuer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Acme {
    /// The ACME directory URL.
    pub server: String,
    /// How the server checks that a domain is ours.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solvers: Vec<Solver>,
}

/// One way to solve an ACME challenge.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Solver {
    /// The HTTP-01 solver, kept as written.
    ///
    /// Edge: the solver config is shown as written; only its presence is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http01: Option<SolverConfig>,
    /// The DNS-01 solver: one entry per provider, plus `cnameStrategy`. A newer cert-manager
    /// may add a provider, which keeps its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<SolverConfig>")]
    pub dns01: Option<BTreeMap<String, SolverConfig>>,
}

/// What cert-manager reports of a `ClusterIssuer`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct ClusterIssuerStatus {
    /// Its conditions, such as `Ready`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<IssuerCondition>,
}

/// A condition of a `ClusterIssuer`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct IssuerCondition {
    /// What it is about, such as `Ready`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Whether it holds.
    pub status: ConditionStatus,
    /// Why, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A condition's status; Kubernetes fixes the three values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the values say it")]
pub enum ConditionStatus {
    True,
    False,
    Unknown,
}
