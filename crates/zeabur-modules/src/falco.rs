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
//! The fields read are in `view`.
//!
//! [sidekick-policyreport]: https://github.com/falcosecurity/falcosidekick/blob/2.35.0/outputs/policyreport.go

use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::DynamicObject;
use zeabur_model::{Origin, ViewGap};

use self::view::Report;
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read};

mod view;

const VERSION: &str = "wgpolicyk8s.io/v1alpha2 at ed0ca5a";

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
    fn of(severity: Option<&str>) -> Self {
        match severity {
            Some("critical") => Self::Critical,
            Some("high") => Self::High,
            Some("medium") => Self::Medium,
            Some("low") => Self::Low,
            _ => Self::Info,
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
    pub origin: Origin,
}

/// What a list of reports gives: the alerts, newest first, and the fields that did not read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alerts {
    /// The alerts, newest first.
    pub items: Vec<Alert>,
    /// Fields that could not be read, so what an alert shows is not known.
    pub unread: Vec<ViewGap>,
}

/// Falco's alerts in the namespaced `reports`, newest first.
///
/// # Errors
///
/// When a report is not the shape the view expects at all.
pub fn alerts(reports: &[DynamicObject]) -> Result<Alerts, NotReadable> {
    collect("PolicyReport", reports)
}

/// Falco's alerts in the cluster-wide `reports`, newest first.
///
/// # Errors
///
/// When a report is not the shape the view expects at all.
pub fn cluster_alerts(reports: &[DynamicObject]) -> Result<Alerts, NotReadable> {
    collect("ClusterPolicyReport", reports)
}

fn collect(kind: &str, reports: &[DynamicObject]) -> Result<Alerts, NotReadable> {
    let mut items = Vec::new();
    let mut gaps = Vec::new();
    for object in reports {
        let name = object.metadata.name.clone().unwrap_or_default();
        let report: Report = read(object, VERSION)?;
        let origin = Origin::complete(
            &format!("{}/{}", POLICY_REPORTS.group, POLICY_REPORTS.version),
            kind,
            object.metadata.namespace.as_deref(),
            &name,
        );
        let mut own = Vec::new();
        let results = report.results.read("results", VERSION, &mut own);
        for (index, result) in results.into_iter().flatten().enumerate() {
            let Some(result) = result.read(&format!("results[{index}]"), VERSION, &mut own) else {
                continue;
            };
            if result
                .source
                .get("results[].source", VERSION, &mut own)
                .map(String::as_str)
                == Some(SOURCE)
            {
                items.push(alert(
                    &result,
                    origin.clone().with_field(format!("results[{index}]")),
                    &mut own,
                ));
            }
        }
        gaps.extend(own.into_iter().map(|gap| gap.of(&name)));
    }
    items.sort_by(|a, b| {
        b.happened_at
            .cmp(&a.happened_at)
            .then_with(|| a.rule.cmp(&b.rule))
    });
    Ok(Alerts {
        items,
        unread: unique(&gaps),
    })
}

fn alert(result: &view::Result, origin: Origin, gaps: &mut Vec<ViewGap>) -> Alert {
    let filled = |text: Option<&String>| text.filter(|s| !s.is_empty()).cloned();
    let properties = result.properties.get("results[].properties", VERSION, gaps);
    let property = |key: &str| {
        properties
            .and_then(|p| p.get(key))
            .filter(|s| !s.is_empty() && *s != "<NA>" && *s != "<nil>")
            .cloned()
    };
    let subject = result
        .resources
        .get("results[].resources", VERSION, gaps)
        .and_then(|resources| resources.first())
        .filter(|r| r.kind.as_deref() == Some("Pod"))
        .and_then(|r| r.name.clone());
    Alert {
        rule: result
            .rule
            .get("results[].rule", VERSION, gaps)
            .cloned()
            .unwrap_or_default(),
        severity: Severity::of(
            result
                .severity
                .get("results[].severity", VERSION, gaps)
                .map(String::as_str),
        ),
        happened_at: time(result, gaps).or_else(|| {
            property("evt.time")
                .and_then(|ns| ns.parse::<i128>().ok())
                .and_then(|ns| Timestamp::from_nanosecond(ns).ok())
        }),
        pod: property("k8s.pod.name").or(subject),
        container: property("container.name"),
        command: property("proc.cmdline"),
        user: property("user.name"),
        output: filled(result.message.get("results[].message", VERSION, gaps)).unwrap_or_default(),
        source: result
            .policy
            .get("results[].policy", VERSION, gaps)
            .cloned()
            .unwrap_or_default(),
        origin,
    }
}

/// The result's `timestamp`, unless it is too early to be an alert's (see the module docs).
fn time(result: &view::Result, gaps: &mut Vec<ViewGap>) -> Option<Timestamp> {
    const EARLIEST: i64 = 1_000_000_000;
    let timestamp = result.timestamp.get("results[].timestamp", VERSION, gaps)?;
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
        alerts(&[report]).unwrap().items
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
    fn a_result_that_does_not_read_is_a_gap_and_the_others_still_read() {
        let found = alerts(&[report(&json!([
            "not an object",
            {"rule": "Terminal shell in container", "policy": "syscall", "source": "Falco",
             "severity": "low", "timestamp": "yesterday", "properties": {"user.name": "root"}}
        ]))])
        .unwrap();
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].user.as_deref(), Some("root"));
        assert_eq!(found.items[0].happened_at, None);
        let paths: Vec<&str> = found.unread.iter().map(|g| g.path.as_str()).collect();
        assert_eq!(paths, ["results[0]", "results[].timestamp"]);
        assert_eq!(
            found.unread[0].object.as_deref(),
            Some("falco-policy-report")
        );
    }

    #[test]
    fn the_examples_of_the_pinned_commit_read() {
        for object in serde_saphyr::from_multiple::<DynamicObject>(include_str!(
            "../fixtures/upstream/policy-report-ed0ca5a/sample-falco-policy.yaml"
        ))
        .unwrap()
        {
            // The sample sets no `source`, so none of its results is falcosidekick's.
            let found = alerts(&[object]).unwrap();
            assert_eq!(found.items, []);
            assert_eq!(found.unread, []);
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
