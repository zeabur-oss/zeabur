//! cert-manager's `ClusterIssuers` as Zeabur lists them. Zeabur reads issuers and does not write
//! them: a DNS-01 issuer is made with `kubectl` (`docs/zh-TW/configure/domains.mdx`).

use std::collections::BTreeMap;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_kube::DynamicObject;

use crate::Read;

/// `cert-manager.io/v1` `ClusterIssuer`.
pub const CLUSTER_ISSUERS: Read = Read {
    group: "cert-manager.io",
    version: "v1",
    resource: "clusterissuers",
    kind: "ClusterIssuer",
};

/// What Zeabur reads of a `ClusterIssuer`.
#[derive(Default, Deserialize)]
struct ClusterIssuer {
    #[serde(default)]
    spec: Spec,
    #[serde(default)]
    status: Status,
}

#[derive(Default, Deserialize)]
struct Spec {
    acme: Option<Acme>,
}

#[derive(Default, Deserialize)]
struct Acme {
    server: Option<String>,
    #[serde(default)]
    solvers: Vec<Solver>,
}

/// One challenge solver: `http01`, or `dns01` with one key per provider.
#[derive(Deserialize)]
struct Solver {
    http01: Option<IgnoredAny>,
    #[expect(
        clippy::zero_sized_map_values,
        reason = "only the keys are read, one per DNS provider"
    )]
    dns01: Option<BTreeMap<String, IgnoredAny>>,
}

#[derive(Default, Deserialize)]
struct Status {
    #[serde(default)]
    conditions: Vec<Condition>,
}

#[derive(Deserialize)]
struct Condition {
    #[serde(rename = "type")]
    kind: Option<String>,
    status: Option<String>,
    message: Option<String>,
}

impl ClusterIssuer {
    /// Whether the issuer can issue a wildcard certificate: an ACME one needs a DNS-01 solver; a
    /// CA, Vault or self-signed one can.
    fn issues_wildcards(&self) -> bool {
        self.spec
            .acme
            .as_ref()
            .is_none_or(|acme| acme.solvers.iter().any(|s| s.dns01.is_some()))
    }
}

/// Whether an issuer is ready, from its `Ready` condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Readiness {
    /// `Ready` is `True`.
    Ready,
    /// `Ready` is `False`.
    NotReady,
    /// No `Ready` condition yet.
    Unknown,
}

/// One `ClusterIssuer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssuerView {
    /// Its name.
    pub name: String,
    /// It uses Let's Encrypt's staging server.
    pub staging: bool,
    /// Its challenge solvers: `http01`, or `dns01` with the provider, as `dns01:cloudflare`.
    pub solvers: Vec<String>,
    /// It can issue wildcard certificates.
    pub wildcards: bool,
    /// Its `Ready` condition.
    pub ready: Readiness,
    /// The condition's message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn solver_name(solver: &Solver) -> Option<String> {
    if solver.http01.is_some() {
        return Some("http01".to_owned());
    }
    let provider = solver
        .dns01
        .as_ref()?
        .keys()
        .find(|k| *k != "cnameStrategy")?;
    Some(format!("dns01:{provider}"))
}

/// One `ClusterIssuer` as Zeabur shows it.
#[must_use]
pub fn issuer(object: &DynamicObject) -> IssuerView {
    let parsed = ClusterIssuer::deserialize(&object.data).ok();
    let wildcards = parsed.as_ref().is_some_and(ClusterIssuer::issues_wildcards);
    let read = parsed.unwrap_or_default();
    let acme = read.spec.acme.as_ref();
    let condition = read
        .status
        .conditions
        .iter()
        .find(|c| c.kind.as_deref() == Some("Ready"));
    let ready = match condition.and_then(|c| c.status.as_deref()) {
        Some("True") => Readiness::Ready,
        Some("False") => Readiness::NotReady,
        _ => Readiness::Unknown,
    };
    IssuerView {
        staging: acme
            .and_then(|a| a.server.as_deref())
            .is_some_and(|s| s.contains("staging")),
        solvers: acme.map_or_else(Vec::new, |a| {
            a.solvers.iter().filter_map(solver_name).collect()
        }),
        wildcards,
        ready,
        message: condition.and_then(|c| c.message.clone()),
        name: object.metadata.name.clone().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_dns01_issuer_issues_wildcards_and_shows_its_readiness() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt-dns"},
            "spec": {"acme": {"server": "https://acme-v02.api.letsencrypt.org/directory",
                "solvers": [{"dns01": {"cloudflare": {"apiTokenSecretRef": {"name": "cloudflare-dns"}}}}]}},
            "status": {"conditions": [{"type": "Ready", "status": "True", "message": "registered"}]}
        })));
        assert_eq!(view.solvers, ["dns01:cloudflare"]);
        assert!(view.wildcards);
        assert!(!view.staging);
        assert_eq!(view.ready, Readiness::Ready);
    }

    #[test]
    fn the_charts_http01_issuer_cannot_issue_wildcards() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt"},
            "spec": {"acme": {"server": "https://acme-staging-v02.api.letsencrypt.org/directory",
                "solvers": [{"http01": {"ingress": {"ingressClassName": "traefik"}}}]}}
        })));
        assert_eq!(view.solvers, ["http01"]);
        assert!(view.staging);
        assert!(!view.wildcards);
        assert_eq!(view.ready, Readiness::Unknown);
    }

    #[test]
    fn an_issuer_that_does_not_parse_cannot_issue_wildcards() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "broken"},
            "spec": {"acme": {"solvers": [{"dns01": "cloudflare"}]}}
        })));
        assert!(!view.wildcards);
        assert!(view.solvers.is_empty());
        assert_eq!(view.ready, Readiness::Unknown);
    }
}
