//! Falco: what it flagged at run time (a shell in a container, a sensitive file read), from the
//! policy reports falcosidekick writes [sidekick-policyreport].
//!
//! Falcosidekick appends each alert to the `PolicyReport` `falco-policy-report` of the namespace
//! named by its `k8s.ns.name` (or `ka.target.namespace`) field, and an alert without one to the
//! `ClusterPolicyReport` `falco-cluster-policy-report`. A report keeps its newest
//! `policyreport.maxevents` results (100 when Zeabur Catalog installs Falco), so these are recent
//! alerts, not all of them. Kubernetes' RBAC on `policyreports` decides who reads them; Zeabur
//! reads as the person.
//!
//! A result's `timestamp` is the alert's time from falcosidekick 2.35.0 on; earlier versions
//! write only its seconds within the minute, so a time before 2001 is replaced by the `evt.time`
//! field when the rule outputs it.
//!
//! The fields read are in [`crd`].
//!
//! [sidekick-policyreport]: https://github.com/falcosecurity/falcosidekick/blob/2.35.0/outputs/policyreport.go

use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::{ObjectReference, Status, WorkloadRef};

use self::crd::{PolicyResult, Report};
use crate::{Module, Read};

pub mod crd;

/// The `apiVersion` a policy report is read as, named in a gap.
const VERSION: &str = "wgpolicyk8s.io/v1alpha2";

/// The module.
pub static MODULE: Module = Module {
    id: "falco",
    component: Some("falco"),
    capability: "runtime-security",
    reads: &[POLICY_REPORTS, CLUSTER_POLICY_REPORTS],
    http: &[],
};

/// `wgpolicyk8s.io/v1alpha2` `PolicyReport`, in the project's namespace.
pub const POLICY_REPORTS: Read = Read {
    group: "wgpolicyk8s.io",
    version: "v1alpha2",
    resource: "policyreports",
    kind: "PolicyReport",
};

/// `wgpolicyk8s.io/v1alpha2` `ClusterPolicyReport`: alerts without a namespace.
pub const CLUSTER_POLICY_REPORTS: Read = Read {
    group: "wgpolicyk8s.io",
    version: "v1alpha2",
    resource: "clusterpolicyreports",
    kind: "ClusterPolicyReport",
};

/// The `source` falcosidekick gives its results; other producers share the API.
const SOURCE: &str = "Falco";

/// Falco's priority as falcosidekick maps it to a report severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FalcoSeverity)]
pub enum Severity {
    /// Debug or Informational.
    Info,
    /// Notice.
    Low,
    /// Warning.
    Medium,
    /// Error.
    High,
    /// Critical, Alert or Emergency.
    Critical,
}

impl Severity {
    const fn of(severity: Option<crd::Severity>) -> Self {
        match severity {
            Some(crd::Severity::Critical) => Self::Critical,
            Some(crd::Severity::High) => Self::High,
            Some(crd::Severity::Medium) => Self::Medium,
            Some(crd::Severity::Low) => Self::Low,
            Some(crd::Severity::Info | crd::Severity::Unknown) | None => Self::Info,
        }
    }
}

/// One alert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FalcoAlert)]
pub struct Alert {
    /// The rule that fired (`Terminal shell in container`).
    pub rule: String,
    /// How serious Falco's rule says it is.
    pub severity: Severity,
    /// When it happened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub happened_at: Option<Timestamp>,
    /// The pod it concerns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pod: Option<String>,
    /// The service of the project whose pod it is, also when the pod is gone. Absent for an alert
    /// about the cluster, and when no service runs such a pod.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<WorkloadRef>,
    /// The container it concerns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// The command line that triggered it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The user it ran as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Falco's own sentence, with every field it names.
    pub output: String,
    /// Falco's event source (`syscall`, `k8s_audit`).
    pub source: String,
    /// The report result it was read from.
    pub origin: ObjectReference,
}

/// What a list of reports gives: the alerts, newest first, and the reports that did not read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alerts {
    /// The alerts, newest first.
    pub items: Vec<Alert>,
    /// The reports that do not read as their kind, so their alerts are not known.
    pub errors: Vec<Status>,
}

/// Falco's alerts in the namespaced `reports`, newest first.
///
/// A report that does not read as its kind is named in `errors`; the others still read.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn alerts(reports: &[DynamicObject]) -> Alerts {
    collect("PolicyReport", reports)
}

/// Falco's alerts in the cluster-wide `reports`, newest first.
///
/// A report that does not read as its kind is named in `errors`; the others still read.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn cluster_alerts(reports: &[DynamicObject]) -> Alerts {
    collect("ClusterPolicyReport", reports)
}

/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
fn collect(kind: &str, reports: &[DynamicObject]) -> Alerts {
    let mut items = Vec::new();
    let mut gaps = Vec::new();
    for object in reports {
        let name = object.metadata.name.clone().unwrap_or_default();
        let report = match serde_json::from_value::<Report>(object.data.clone()) {
            Ok(report) => report,
            Err(error) => {
                gaps.push(Status::invalid_field(VERSION, kind, &name, "", &error));
                continue;
            }
        };
        let origin = ObjectReference::complete(
            &format!("{}/{}", POLICY_REPORTS.group, POLICY_REPORTS.version),
            kind,
            object.metadata.namespace.as_deref(),
            &name,
        );
        for (index, result) in report.results.iter().enumerate() {
            if result.source.as_deref() == Some(SOURCE) {
                items.push(alert(
                    result,
                    origin.clone().with_field(format!("results[{index}]")),
                ));
            }
        }
    }
    items.sort_by(|a, b| {
        b.happened_at
            .cmp(&a.happened_at)
            .then_with(|| a.rule.cmp(&b.rule))
    });
    Alerts {
        items,
        errors: gaps,
    }
}

fn alert(result: &PolicyResult, origin: ObjectReference) -> Alert {
    let filled = |text: Option<&String>| text.filter(|s| !s.is_empty()).cloned();
    let property = |key: &str| {
        result
            .properties
            .as_ref()
            .and_then(|p| p.get(key))
            .filter(|s| !s.is_empty() && *s != "<NA>" && *s != "<nil>")
            .cloned()
    };
    let subject = result
        .resources
        .as_ref()
        .and_then(|resources| resources.first())
        .filter(|r| r.kind.as_deref() == Some("Pod"))
        .and_then(|r| r.name.clone());
    Alert {
        rule: result.rule.clone().unwrap_or_default(),
        severity: Severity::of(result.severity),
        happened_at: time(result).or_else(|| {
            property("evt.time")
                .and_then(|ns| ns.parse::<i128>().ok())
                .and_then(|ns| Timestamp::from_nanosecond(ns).ok())
        }),
        pod: property("k8s.pod.name").or(subject),
        service: None,
        container: property("container.name"),
        command: property("proc.cmdline"),
        user: property("user.name"),
        output: filled(result.message.as_ref()).unwrap_or_default(),
        source: result.policy.clone(),
        origin,
    }
}

/// The result's `timestamp`, unless it is too early to be an alert's (see the module docs).
fn time(result: &PolicyResult) -> Option<Timestamp> {
    const EARLIEST: i64 = 1_000_000_000;
    let timestamp = result.timestamp?;
    let seconds = timestamp.seconds.filter(|s| *s >= EARLIEST)?;
    Timestamp::new(seconds, timestamp.nanos.unwrap_or_default()).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    type Value = serde_json::Value;

    fn report(results: &Value) -> DynamicObject {
        serde_json::from_value(json!({
            "apiVersion": "wgpolicyk8s.io/v1alpha2", "kind": "PolicyReport",
            "metadata": {"name": "falco-policy-report", "namespace": "shop"},
            "results": results,
        }))
        .unwrap()
    }

    fn items(report: DynamicObject) -> Vec<Alert> {
        alerts(&[report]).items
    }

    /// A result as falcosidekick 2.35.0 wrote it on the k3s test cluster.
    fn shadow_read() -> Value {
        json!({
            "category": "SI - System and Information Integrity",
            "message": "14:34:14.423441584: Warning Sensitive file opened for reading by non-trusted program | file=/etc/shadow",
            "policy": "syscall",
            "properties": {
                "container.name": "talker",
                "evt.time": "1792679654423441584",
                "k8s.ns.name": "shop",
                "k8s.pod.name": "talker-5896db5447-9fr5j",
                "proc.aname[2]": "<nil>",
                "proc.cmdline": "cat /etc/shadow",
                "user.name": "root"
            },
            "resources": [{"apiVersion": "v1", "kind": "Pod", "name": "talker-5896db5447-9fr5j", "namespace": "shop"}],
            "result": "warn",
            "rule": "Read sensitive file untrusted",
            "severity": "medium",
            "source": "Falco",
            "timestamp": {"nanos": 423_441_584, "seconds": 1_792_679_654_i64}
        })
    }

    #[test]
    fn a_result_gives_rule_severity_time_pod_container_and_command() {
        let alerts = items(report(&json!([shadow_read()])));
        let alert = &alerts[0];
        assert_eq!(alert.rule, "Read sensitive file untrusted");
        assert_eq!(alert.severity, Severity::Medium);
        assert_eq!(
            alert.happened_at.map(|t| t.to_string()).as_deref(),
            Some("2026-10-22T14:34:14.423441584Z")
        );
        assert_eq!(alert.pod.as_deref(), Some("talker-5896db5447-9fr5j"));
        assert_eq!(alert.container.as_deref(), Some("talker"));
        assert_eq!(alert.command.as_deref(), Some("cat /etc/shadow"));
        assert_eq!(alert.user.as_deref(), Some("root"));
        assert_eq!(alert.source, "syscall");
        assert_eq!(alert.origin.namespace.as_deref(), Some("shop"));
        assert_eq!(alert.origin.field_path.as_deref(), Some("results[0]"));
    }

    #[test]
    fn a_seconds_within_the_minute_timestamp_gives_way_to_the_event_time() {
        let mut old = shadow_read();
        old["timestamp"] = json!({"seconds": 14, "nanos": 423_441_584});
        let alerts = items(report(&json!([old])));
        assert_eq!(
            alerts[0].happened_at.map(|t| t.to_string()).as_deref(),
            Some("2026-10-22T14:34:14.423441584Z")
        );
        old["properties"]
            .as_object_mut()
            .unwrap()
            .remove("evt.time");
        assert_eq!(items(report(&json!([old])))[0].happened_at, None);
    }

    #[test]
    fn other_producers_results_are_left_out_and_the_newest_comes_first() {
        let mut later = shadow_read();
        later["rule"] = json!("Terminal shell in container");
        later["severity"] = json!("low");
        later["timestamp"]["seconds"] = json!(1_792_679_700_i64);
        let kyverno = json!({"policy": "require-labels", "rule": "check", "source": "kyverno", "result": "fail"});
        let alerts = items(report(&json!([shadow_read(), kyverno, later])));
        let rules: Vec<&str> = alerts.iter().map(|a| a.rule.as_str()).collect();
        assert_eq!(
            rules,
            [
                "Terminal shell in container",
                "Read sensitive file untrusted"
            ]
        );
        assert_eq!(alerts[0].severity, Severity::Low);
        assert_eq!(alerts[0].origin.field_path.as_deref(), Some("results[2]"));
    }

    #[test]
    fn missing_fields_are_absent_not_placeholders() {
        let alerts = items(report(&json!([{
            "rule": "Contact K8S API Server From Container", "policy": "syscall", "source": "Falco",
            "severity": "high",
            "properties": {"container.name": "<NA>"}
        }])));
        assert_eq!(alerts[0].container, None);
        assert_eq!(alerts[0].pod, None);
        assert_eq!(alerts[0].severity, Severity::High);
    }

    #[test]
    fn a_report_that_does_not_read_is_named_and_the_others_still_read() {
        let bad = |results: Value| {
            let mut object = report(&results);
            object.metadata.name = Some("bad".to_owned());
            object
        };
        let found = alerts(&[
            bad(json!(["not an object"])),
            bad(json!([{"rule": "No policy", "source": "Falco"}])),
            bad(json!([{"policy": "syscall", "source": "Falco", "timestamp": "yesterday"}])),
            report(
                &json!([{"rule": "Terminal shell in container", "policy": "syscall",
                "source": "Falco", "severity": "low", "properties": {"user.name": "root"}}]),
            ),
        ]);
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].user.as_deref(), Some("root"));
        assert_eq!(found.errors.len(), 3);
        assert!(
            found
                .errors
                .iter()
                .all(|e| e.details.as_ref().map(|d| d.name.as_str()) == Some("bad"))
        );
    }

    #[test]
    fn a_report_with_no_results_has_no_alerts_and_no_gap() {
        let empty = serde_json::from_value(json!({
            "apiVersion": "wgpolicyk8s.io/v1alpha2", "kind": "PolicyReport",
            "metadata": {"name": "falco-policy-report", "namespace": "shop"}
        }))
        .unwrap();
        let found = alerts(&[empty]);
        assert_eq!((found.items, found.errors), (Vec::new(), Vec::new()));
    }

    #[test]
    fn the_examples_of_the_pinned_commit_read() {
        for object in serde_saphyr::from_multiple::<DynamicObject>(include_str!(
            "../fixtures/upstream/policy-report-ed0ca5a/sample-falco-policy.yaml"
        ))
        .unwrap()
        {
            // The sample sets no `source`, so none of its results is falcosidekick's.
            let found = alerts(&[object]);
            assert_eq!(found.items, []);
            assert_eq!(found.errors, []);
        }
    }

    #[test]
    fn extra_fields_and_a_new_severity_still_read() {
        let alerts = items(report(&json!([{
            "rule": "New rule", "policy": "syscall", "source": "Falco",
            "severity": "catastrophic", "result": "maybe", "futureField": {"a": 1},
            "resources": [{"kind": "Pod", "name": "p", "uid": "x"}]
        }])));
        assert_eq!(alerts[0].severity, Severity::Info);
        assert_eq!(alerts[0].pod.as_deref(), Some("p"));
    }
}
