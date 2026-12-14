//! cert-manager's `ClusterIssuers` as Zeabur lists them. Zeabur reads issuers and does not write
//! them: a DNS-01 issuer is made with `kubectl` (`docs/zh-TW/configure/domains.mdx`).
//!
//! The fields read are in [`crd`].

use serde::Serialize;
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::readiness::{self, Condition, Readiness};
use zeabur_model::{Health, Status, placement};

use self::crd::{Acme, ClusterIssuer, ClusterIssuerSpec};
use crate::{Read, try_parsed};

pub mod crd;

/// The `apiVersion` of `ClusterIssuer`, named in a gap.
const VERSION: &str = "cert-manager.io/v1";
const KIND: &str = "ClusterIssuer";

/// `cert-manager.io/v1` `ClusterIssuer`.
pub const CLUSTER_ISSUERS: Read = Read {
    group: "cert-manager.io",
    version: "v1",
    resource: "clusterissuers",
    kind: "ClusterIssuer",
};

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
    /// What its status dot shows, from `readiness`; cert-manager always writes `Ready`.
    pub health: Health,
    /// Its kstatus readiness; none when its `status` does not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// Its `status.conditions`, as cert-manager writes them.
    pub conditions: Vec<Condition>,
    /// Fields that could not be read, so a conclusion above is not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

/// The challenge solvers of an ACME issuer, `http01`, or `dns01` with the provider, and whether
/// it can issue wildcards: it needs a DNS-01 solver.
fn acme_solvers(acme: &Acme) -> (Vec<String>, bool) {
    let names: Vec<String> = acme
        .solvers
        .iter()
        .filter_map(|solver| {
            if solver.http01.is_some() {
                return Some("http01".to_owned());
            }
            let provider = solver
                .dns01
                .as_ref()?
                .keys()
                .find(|key| *key != "cnameStrategy")?;
            Some(format!("dns01:{provider}"))
        })
        .collect();
    let wildcards = names.iter().any(|name| name.starts_with("dns01:"));
    (names, wildcards)
}

/// The spec and status of `object`, and the gap when a part does not read. A status that does not
/// read leaves the spec; a spec that does not read leaves nothing.
///
/// Edge: reads the spec alone when the whole object does not read, so it removes `status` from the
/// generic object.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "reads the spec alone when the whole object does not read"
)]
fn parts(object: &DynamicObject) -> (Option<ClusterIssuer>, Option<Status>) {
    let name = object.metadata.name.as_deref().unwrap_or_default();
    match try_parsed::<ClusterIssuer>(object) {
        Ok(issuer) => (Some(issuer), None),
        Err(whole) => {
            let mut bare = object.clone();
            let status = bare
                .data
                .as_object_mut()
                .and_then(|data| data.remove("status"));
            match try_parsed::<ClusterIssuer>(&bare) {
                Ok(issuer) if status.is_some() => (
                    Some(issuer),
                    Some(Status::invalid_field(
                        VERSION,
                        KIND,
                        name,
                        "status",
                        &whole.error,
                    )),
                ),
                _ if object.data.get("spec").is_none() => (
                    None,
                    Some(Status::required_field(VERSION, KIND, name, "spec")),
                ),
                _ => (
                    None,
                    Some(Status::invalid_field(
                        VERSION,
                        KIND,
                        name,
                        "spec",
                        &whole.error,
                    )),
                ),
            }
        }
    }
}

/// One `ClusterIssuer` as Zeabur shows it. A part that does not read is an error in `errors`, and
/// the conclusions that need it are unknown: a spec that does not read cannot issue wildcards.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn issuer(object: &DynamicObject) -> IssuerView {
    let (issuer, gap) = parts(object);
    let spec = issuer.as_ref().map(|i| &i.spec);
    let (solvers, wildcards, staging) = match spec {
        None => (Vec::new(), false, false),
        // A CA, Vault or self-signed issuer has no challenge, so it can issue wildcards.
        Some(ClusterIssuerSpec { acme: None }) => (Vec::new(), true, false),
        Some(ClusterIssuerSpec { acme: Some(acme) }) => {
            let (solvers, wildcards) = acme_solvers(acme);
            (solvers, wildcards, acme.server.contains("staging"))
        }
    };
    // A gap with a parsed issuer is in its `status`, so its conditions are not known.
    let status_reads = issuer.is_none() || gap.is_none();
    let mut errors: Vec<Status> = gap.into_iter().collect();
    let (readiness, conditions) = if status_reads {
        match crate::generic_status(object) {
            Ok(status) => (
                Some(readiness::generic(&object.metadata, &status).readiness),
                status.conditions,
            ),
            Err(unread) => {
                errors.push(unread.status());
                (None, Vec::new())
            }
        }
    } else {
        (None, Vec::new())
    };
    IssuerView {
        name: object.metadata.name.clone().unwrap_or_default(),
        staging,
        solvers,
        wildcards,
        health: placement::health_once_ready(readiness),
        readiness,
        conditions,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_model::readiness::Reason;

    use super::*;

    #[test]
    fn readiness_follows_the_conditions_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(json!({}), conditions.as_ref());
            let view = issuer(&object(json!({
                "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
                "metadata": {"name": "ca"}, "spec": {"ca": {"secretName": "root"}},
                "status": status
            })));
            assert_eq!(
                view.readiness.map(|r| (r.status, r.reason)),
                Some(readiness)
            );
            assert_eq!(view.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }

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
        })));
        assert_eq!(view.solvers, ["dns01:cloudflare"]);
        assert!(view.wildcards);
        assert!(!view.staging);
        assert_eq!(view.health, Health::Ok);
        assert_eq!(view.errors, []);
    }

    #[test]
    fn the_charts_http01_issuer_cannot_issue_wildcards() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt"},
            "spec": {"acme": {"server": "https://acme-staging-v02.api.letsencrypt.org/directory",
                "privateKeySecretRef": {"name": "letsencrypt"},
                "solvers": [{"http01": {"ingress": {"ingressClassName": "traefik"}}}]}}
        })));
        assert_eq!(view.solvers, ["http01"]);
        assert!(view.staging);
        assert!(!view.wildcards);
        assert_eq!(
            view.readiness.map(|r| r.reason),
            Some(Reason::NoReadyCondition)
        );
    }

    #[test]
    fn an_issuer_without_acme_issues_wildcards() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "ca"}, "spec": {"ca": {"secretName": "root"}},
            "status": {"conditions": [{"type": "Ready", "status": "False"}]}
        })));
        assert!(view.wildcards);
        assert_eq!(view.health, Health::Progress);
    }

    #[test]
    fn a_spec_that_does_not_read_leaves_the_wildcard_conclusion_unknown() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "broken"},
            "spec": {"acme": {"server": "https://acme.example.com", "solvers": {"dns01": "cloudflare"}}},
            "status": {"conditions": [{"type": "Ready", "status": "True"}]}
        })));
        assert!(!view.wildcards);
        assert_eq!(view.solvers, Vec::<String>::new());
        assert_eq!(view.readiness.map(|r| r.reason), Some(Reason::Ready));
        assert_eq!(view.errors.len(), 1);
        assert_eq!(view.errors[0].reason, "Invalid");
        let cause = &view.errors[0].causes()[0];
        assert_eq!(cause.field, "spec");
        assert_eq!(cause.reason, "FieldValueInvalid");
    }

    #[test]
    fn a_status_that_does_not_read_is_a_gap_and_the_spec_still_reads() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "odd"},
            "spec": {"acme": {"server": "https://acme.example.com",
                "solvers": [{"dns01": {"cloudflare": {}}}]}},
            "status": {"conditions": [{"type": "Ready", "status": "Maybe"}]}
        })));
        assert!(view.wildcards);
        assert_eq!((view.readiness, view.health), (None, Health::Idle));
        let paths: Vec<&str> = view
            .errors
            .iter()
            .flat_map(Status::causes)
            .map(|c| c.field.as_str())
            .collect();
        assert_eq!(paths, ["status"]);
    }

    #[test]
    fn a_missing_spec_is_a_gap_and_a_missing_status_is_not() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "bare"}
        })));
        assert!(!view.wildcards);
        assert_eq!(
            view.readiness.map(|r| r.reason),
            Some(Reason::NoReadyCondition)
        );
        let paths: Vec<&str> = view
            .errors
            .iter()
            .flat_map(Status::causes)
            .map(|c| c.field.as_str())
            .collect();
        assert_eq!(paths, ["spec"]);
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let example: DynamicObject = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/cert-manager-v1.21.3/issuer-example.yaml"
        ))
        .unwrap();
        let view = issuer(&example);
        assert_eq!(view.solvers, ["dns01:route53"]);
        assert!(view.wildcards);
        assert_eq!(view.errors, []);
    }

    #[test]
    fn extra_fields_and_a_new_provider_still_read() {
        let view = issuer(&object(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "new"},
            "spec": {"somethingNew": 1, "acme": {"server": "https://acme.example.com", "newField": [],
                "solvers": [{"selector": {}, "dns01": {"cnameStrategy": "Follow", "futureDNS": {"a": 1}}}]}},
            "status": {"extra": true, "conditions": [
                {"type": "Ready", "status": "True", "extra": 1},
                {"type": "AConditionALaterReleaseAdds", "status": "Unknown"}]}
        })));
        assert_eq!(view.solvers, ["dns01:futureDNS"]);
        assert!(view.wildcards);
        assert_eq!(view.health, Health::Ok);
        assert_eq!(view.errors, []);
    }
}
