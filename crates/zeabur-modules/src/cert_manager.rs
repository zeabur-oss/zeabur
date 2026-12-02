//! cert-manager's `ClusterIssuers` as Zeabur lists them. Zeabur reads issuers and does not write
//! them: a DNS-01 issuer is made with `kubectl` (`docs/zh-TW/configure/domains.mdx`).
//!
//! The fields read are in `view`.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::DynamicObject;
use zeabur_model::{Field, ViewGap};

use self::view::{Acme, Issuer, Solver, Status};
use crate::view::{read, unique};
use crate::{NotReadable, Read};

mod view;

const VERSION: &str = "cert-manager v1.21.3";

/// `cert-manager.io/v1` `ClusterIssuer`.
pub const CLUSTER_ISSUERS: Read = Read {
    group: "cert-manager.io",
    version: "v1",
    resource: "clusterissuers",
    kind: "ClusterIssuer",
};

/// Whether an issuer is ready, from its `Ready` condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Readiness {
    /// `Ready` is `True`.
    Ready,
    /// `Ready` is `False`.
    NotReady,
    /// No `Ready` condition yet, or one that does not say.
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
    /// It can issue wildcard certificates. `false` when its solvers cannot be read.
    pub wildcards: bool,
    /// Its `Ready` condition.
    pub ready: Readiness,
    /// The condition's message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Fields that could not be read, so a conclusion above is not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<ViewGap>,
}

fn solver_name(solver: &Solver, gaps: &mut Vec<ViewGap>) -> Option<String> {
    if solver
        .http01
        .get("spec.acme.solvers[].http01", VERSION, gaps)
        .is_some()
    {
        return Some("http01".to_owned());
    }
    let dns01 = solver
        .dns01
        .get("spec.acme.solvers[].dns01", VERSION, gaps)?;
    let provider = dns01.keys().find(|key| *key != "cnameStrategy")?;
    Some(format!("dns01:{provider}"))
}

/// The challenge solvers of an ACME issuer, and whether it can issue wildcards: it needs a
/// DNS-01 solver.
fn acme_solvers(acme: &Acme, gaps: &mut Vec<ViewGap>) -> (Vec<String>, bool) {
    let Some(solvers) = acme.solvers.get("spec.acme.solvers", VERSION, gaps) else {
        return (Vec::new(), false);
    };
    let names: Vec<String> = solvers
        .iter()
        .filter_map(|solver| solver_name(solver, gaps))
        .collect();
    let wildcards = names.iter().any(|name| name.starts_with("dns01:"));
    (names, wildcards)
}

/// One `ClusterIssuer` as Zeabur shows it.
///
/// # Errors
///
/// When the object is not the shape the view expects at all, such as a `spec` that is not a map.
pub fn issuer(object: &DynamicObject) -> Result<IssuerView, NotReadable> {
    let parsed: Issuer = read(object, VERSION)?;
    let mut gaps = Vec::new();
    let (solvers, wildcards, staging) = match &parsed.spec {
        None => {
            gaps.push(ViewGap::unset("spec", VERSION));
            (Vec::new(), false, false)
        }
        // A CA, Vault or self-signed issuer has no challenge, so it can issue wildcards.
        Some(spec) if matches!(spec.acme, Field::Absent) => (Vec::new(), true, false),
        Some(spec) => spec.acme.get("spec.acme", VERSION, &mut gaps).map_or(
            (Vec::new(), false, false),
            |acme| {
                let (solvers, wildcards) = acme_solvers(acme, &mut gaps);
                let staging = acme
                    .server
                    .get("spec.acme.server", VERSION, &mut gaps)
                    .is_some_and(|server| server.contains("staging"));
                (solvers, wildcards, staging)
            },
        ),
    };
    let (ready, message) = match &parsed.status {
        None => {
            gaps.push(ViewGap::unset("status", VERSION));
            (Readiness::Unknown, None)
        }
        Some(status) => ready(status, &mut gaps),
    };
    Ok(IssuerView {
        name: object.metadata.name.clone().unwrap_or_default(),
        staging,
        solvers,
        wildcards,
        ready,
        message,
        unread: unique(&gaps),
    })
}

fn ready(status: &Status, gaps: &mut Vec<ViewGap>) -> (Readiness, Option<String>) {
    let Some(conditions) = status.conditions.get("status.conditions", VERSION, gaps) else {
        return (Readiness::Unknown, None);
    };
    let Some(condition) = conditions
        .iter()
        .find(|c| c.r#type.value().is_some_and(|t| t == "Ready"))
    else {
        return (Readiness::Unknown, None);
    };
    let ready = match condition
        .status
        .get("status.conditions[].status", VERSION, gaps)
        .map(String::as_str)
    {
        Some("True") => Readiness::Ready,
        Some("False") => Readiness::NotReady,
        _ => Readiness::Unknown,
    };
    let message = condition
        .message
        .get("status.conditions[].message", VERSION, gaps)
        .cloned();
    (ready, message)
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
                "privateKeySecretRef": {"name": "letsencrypt-dns"},
                "solvers": [{"dns01": {"cloudflare": {"apiTokenSecretRef": {"name": "cloudflare-dns"}}}}]}},
            "status": {"conditions": [{"type": "Ready", "status": "True", "message": "registered"}]}
        })))
        .unwrap();
        assert_eq!(view.solvers, ["dns01:cloudflare"]);
        assert!(view.wildcards);
        assert!(!view.staging);
        assert_eq!(view.ready, Readiness::Ready);
        assert_eq!(view.unread, []);
    }

    #[test]
    fn the_charts_http01_issuer_cannot_issue_wildcards() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt"},
            "spec": {"acme": {"server": "https://acme-staging-v02.api.letsencrypt.org/directory",
                "privateKeySecretRef": {"name": "letsencrypt"},
                "solvers": [{"http01": {"ingress": {"ingressClassName": "traefik"}}}]}}
        })))
        .unwrap();
        assert_eq!(view.solvers, ["http01"]);
        assert!(view.staging);
        assert!(!view.wildcards);
        assert_eq!(view.ready, Readiness::Unknown);
    }

    #[test]
    fn an_issuer_without_acme_issues_wildcards() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "ca"}, "spec": {"ca": {"secretName": "root"}},
            "status": {"conditions": [{"type": "Ready", "status": "False"}]}
        })))
        .unwrap();
        assert!(view.wildcards);
        assert_eq!(view.ready, Readiness::NotReady);
    }

    #[test]
    fn solvers_that_do_not_read_leave_the_wildcard_conclusion_unknown() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "broken"},
            "spec": {"acme": {"server": "https://acme.example.com", "solvers": {"dns01": "cloudflare"}}},
            "status": {"conditions": [{"type": "Ready", "status": "True"}]}
        })))
        .unwrap();
        assert!(!view.wildcards);
        assert_eq!(view.ready, Readiness::Ready);
        assert_eq!(view.unread.len(), 1);
        assert_eq!(view.unread[0].path, "spec.acme.solvers");
    }

    #[test]
    fn a_missing_spec_or_status_is_a_gap_not_a_default() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "bare"}
        })))
        .unwrap();
        assert!(!view.wildcards);
        assert_eq!(view.ready, Readiness::Unknown);
        let paths: Vec<&str> = view.unread.iter().map(|g| g.path.as_str()).collect();
        assert_eq!(paths, ["spec", "status"]);
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let example: DynamicObject = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/cert-manager-v1.21.3/issuer-example.yaml"
        ))
        .unwrap();
        let view = issuer(&example).unwrap();
        assert_eq!(view.solvers, ["dns01:route53"]);
        assert!(view.wildcards);
        assert_eq!(view.unread.len(), 1);
        assert_eq!(view.unread[0].path, "status");
    }

    #[test]
    fn extra_fields_and_a_new_provider_still_read() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "new"},
            "spec": {"somethingNew": 1, "acme": {"server": "https://acme.example.com", "newField": [],
                "solvers": [{"selector": {}, "dns01": {"cnameStrategy": "Follow", "futureDNS": {"a": 1}}}]}},
            "status": {"extra": true, "conditions": [{"type": "Ready", "status": "Maybe", "extra": 1}]}
        })))
        .unwrap();
        assert_eq!(view.solvers, ["dns01:futureDNS"]);
        assert!(view.wildcards);
        assert_eq!(view.ready, Readiness::Unknown);
        assert_eq!(view.unread, []);
    }
}
