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

use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::{ObjectReference, Status, WorkloadKind, WorkloadRef};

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

/// The results a report keeps when Zeabur Catalog installs Falco (`policyreport.maxevents`).
const KEPT: usize = 100;

/// How long an alert is something to look at first: nobody can mark one as seen.
const RECENT: SignedDuration = SignedDuration::from_hours(7 * 24);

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
    /// When it happened, the last time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub happened_at: Option<Timestamp>,
    /// Whether it happened in the last 7 days, or at a time that is not known.
    pub recent: bool,
    /// How many times the report has it: the same rule, container and command.
    pub count: u32,
    /// The pod it concerns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pod: Option<String>,
    /// The service of that pod, told by the pod's name, as the pod can be gone; absent for a pod
    /// of no service, and when the services could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workload: Option<WorkloadRef>,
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
    /// The report result it was read from, the newest one.
    pub origin: ObjectReference,
}

impl Alert {
    /// Sets `recent` for the time `now`.
    pub fn judge(&mut self, now: Timestamp) {
        self.recent = self
            .happened_at
            .is_none_or(|at| now.duration_since(at) <= RECENT);
    }
}

/// What a list of reports gives: the alerts, newest first, and the reports that did not read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alerts {
    /// The alerts, newest first.
    pub items: Vec<Alert>,
    /// A report holds as many results as it keeps, so older alerts can be gone.
    pub full: bool,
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
    let mut full = false;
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
        full |= report.results.len() >= KEPT;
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
        items: once(items),
        full,
        errors: gaps,
    }
}

/// Each alert once, with how many times it is in `alerts`, which are newest first.
fn once(alerts: Vec<Alert>) -> Vec<Alert> {
    let mut found: Vec<Alert> = Vec::new();
    for alert in alerts {
        let same = found.iter_mut().find(|a| {
            a.rule == alert.rule
                && a.origin.namespace == alert.origin.namespace
                && a.pod == alert.pod
                && a.container == alert.container
                && a.command == alert.command
        });
        match same {
            Some(known) => known.count += 1,
            None => found.push(alert),
        }
    }
    found
}

/// An object whose controller makes pods, and the service that those pods are of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maker {
    /// What it is.
    pub kind: MakerKind,
    /// Its name, which the names of its pods start with.
    pub name: String,
    /// The service: the workload itself, the Deployment of a `ReplicaSet`, or the `CronJob` of a
    /// Job.
    pub service: WorkloadRef,
}

/// The kinds of [`Maker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MakerKind {
    /// A workload. The pods of a Deployment have the names of its `ReplicaSet`s.
    Workload(WorkloadKind),
    /// One version of a Deployment.
    ReplicaSet,
}

/// The service whose controller gave a pod the name `pod`. For a pod that is gone: one that is
/// there names its controller itself.
///
/// It is of the maker with the longest name, as `web-api-7d9f-x2x4z` is of `web-api-7d9f` and not
/// of `web`. None when two services fit equally: a `DaemonSet` and a `Job` of one name, or two long
/// names that are the same where Kubernetes cuts them.
#[must_use]
pub fn service_of<'a>(
    pod: &str,
    makers: impl IntoIterator<Item = &'a Maker>,
) -> Option<&'a WorkloadRef> {
    let fitting: Vec<(usize, &WorkloadRef)> = makers
        .into_iter()
        .filter_map(|maker| Some((shared(pod, maker)?, &maker.service)))
        .collect();
    let longest = fitting.iter().map(|(shared, _)| *shared).max()?;
    let mut found = fitting
        .into_iter()
        .filter_map(|(shared, service)| (shared == longest).then_some(service));
    let service = found.next()?;
    found.all(|other| other == service).then_some(service)
}

/// The random end of a pod's name, and the longest text Kubernetes keeps before it ([names]).
///
/// [names]: https://github.com/kubernetes/kubernetes/blob/v1.34.1/staging/src/k8s.io/apiserver/pkg/storage/names/generate.go
const RANDOM: usize = 5;
const KEPT_NAME: usize = 58;

/// How much of the maker's name the name of its pod starts with; `None` for another's pod.
fn shared(pod: &str, maker: &Maker) -> Option<usize> {
    let Maker { kind, name, .. } = maker;
    let whole = pod
        .strip_prefix(name.as_str())
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|rest| names(*kind, rest));
    if whole {
        return Some(name.len());
    }
    let random_end = !matches!(
        kind,
        MakerKind::Workload(WorkloadKind::StatefulSet | WorkloadKind::Deployment)
    );
    if !random_end || pod.len() != KEPT_NAME + RANDOM {
        return None;
    }
    let (kept, end) = pod.split_at_checked(KEPT_NAME)?;
    if !random(end) {
        return None;
    }
    // An Indexed Job keeps its index, and its name is cut before it.
    let indexed = kept
        .strip_suffix('-')
        .and_then(|kept| kept.rsplit_once('-'))
        .filter(|(_, index)| *kind == MakerKind::Workload(WorkloadKind::Job) && number(index))
        .map(|(kept, _)| kept);
    [Some(kept), indexed]
        .into_iter()
        .flatten()
        .find_map(|kept| {
            if format!("{name}-").starts_with(kept) {
                return Some(kept.len().min(name.len()));
            }
            // The cut is in the time that a CronJob puts after its name.
            let made = kept.strip_prefix(name.as_str())?.strip_prefix('-')?;
            (*kind == MakerKind::Workload(WorkloadKind::CronJob) && number(made))
                .then_some(name.len())
        })
}

fn random(s: &str) -> bool {
    s.len() == RANDOM && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a controller of `kind` ends the name of a pod with `rest`, after its own name and `-`.
fn names(kind: MakerKind, rest: &str) -> bool {
    let numbered = |s: &str| {
        s.split_once('-')
            .is_some_and(|(n, end)| number(n) && random(end))
    };
    let MakerKind::Workload(kind) = kind else {
        return random(rest);
    };
    match kind {
        WorkloadKind::Deployment => false,
        WorkloadKind::StatefulSet => number(rest),
        WorkloadKind::DaemonSet => random(rest),
        // An Indexed Job puts the index before the random end.
        WorkloadKind::Job => random(rest) || numbered(rest),
        // **Run now** makes a Job named `<cron job>-manual-<time>`.
        WorkloadKind::CronJob => numbered(rest.strip_prefix("manual-").unwrap_or(rest)),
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
        recent: true,
        count: 1,
        pod: property("k8s.pod.name").or(subject),
        workload: None,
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
    fn the_same_alert_is_listed_once_with_its_count_and_its_last_time() {
        let mut later = shadow_read();
        later["timestamp"]["seconds"] = json!(1_792_679_700_i64);
        let mut other = shadow_read();
        other["properties"]["proc.cmdline"] = json!("head /etc/shadow");
        let alerts = items(report(&json!([shadow_read(), other, later])));
        let counts: Vec<_> = alerts
            .iter()
            .map(|a| (a.command.as_deref().unwrap(), a.count))
            .collect();
        assert_eq!(counts, [("cat /etc/shadow", 2), ("head /etc/shadow", 1)]);
        assert_eq!(alerts[0].origin.field_path.as_deref(), Some("results[2]"));
    }

    /// A workload that makes its pods itself.
    fn maker(kind: WorkloadKind, name: &str) -> Maker {
        Maker {
            kind: MakerKind::Workload(kind),
            name: name.to_owned(),
            service: WorkloadRef {
                kind,
                name: name.to_owned(),
            },
        }
    }

    fn replica_set(name: &str, deployment: &str) -> Maker {
        Maker {
            kind: MakerKind::ReplicaSet,
            name: name.to_owned(),
            ..maker(WorkloadKind::Deployment, deployment)
        }
    }

    #[test]
    fn a_pod_is_of_the_service_whose_controller_would_name_it() {
        use WorkloadKind::{CronJob, DaemonSet, Deployment, Job, StatefulSet};
        let makers = [
            maker(Deployment, "web"),
            replica_set("web-7d9f8c", "web"),
            maker(Deployment, "web-api"),
            replica_set("web-api-7d9f8c", "web-api"),
            maker(StatefulSet, "db"),
            maker(DaemonSet, "agent"),
            maker(CronJob, "nightly"),
            maker(DaemonSet, "sync"),
            maker(Job, "sync"),
            maker(Job, "batch"),
        ];
        for (pod, service) in [
            ("web-7d9f8c-x2x4z", Some("web")),
            ("web-api-7d9f8c-x2x4z", Some("web-api")),
            // Of a Job or a DaemonSet that is gone.
            ("web-migrate-x2x4z", None),
            ("web-db-x2x4z", None),
            ("web-x2x4z", None),
            ("db-0", Some("db")),
            ("db-backup", None),
            ("agent-x2x4z", Some("agent")),
            ("nightly-29012345-x2x4z", Some("nightly")),
            ("nightly-manual-1023101530-x2x4z", Some("nightly")),
            ("webhook-7d9f8c-x2x4z", None),
            ("sync-x2x4z", None),
            ("batch-x2x4z", Some("batch")),
            ("batch-0-x2x4z", Some("batch")),
        ] {
            let found = service_of(pod, &makers).map(|w| w.name.as_str());
            assert_eq!(found, service, "{pod}");
        }
    }

    #[test]
    fn a_long_name_that_kubernetes_cuts_still_tells_the_service() {
        use WorkloadKind::{CronJob, DaemonSet, Job};
        let long = "a".repeat(52);
        let of = |pod: String, makers: &[Maker]| {
            assert_eq!(pod.len(), 63, "{pod}");
            service_of(&pod, makers).map(|service| service.name.clone())
        };

        let agent = format!("{long}-agent-of-all");
        let nightly = format!("{long}b");
        let batch = format!("{long}-batch-of-all");
        let all = [
            maker(DaemonSet, &agent),
            replica_set(&format!("{long}-7d9f8c6b5"), &long),
            replica_set(&format!("{long}-7d9f8xxxx"), &long),
            maker(CronJob, &nightly),
            maker(Job, &batch),
        ];
        // The name itself, the hash of the pod template, the time of a run, and a kept index.
        assert_eq!(of(format!("{long}-agentx2x4z"), &all), Some(agent));
        assert_eq!(of(format!("{long}-7d9f8x2x4z"), &all), Some(long.clone()));
        assert_eq!(of(format!("{long}b-2901x2x4z"), &all), Some(nightly));
        assert_eq!(of(format!("{long}-ba-0-x2x4z"), &all), Some(batch));

        // Two names that are the same up to the cut.
        let two = ["one", "two"].map(|end| maker(DaemonSet, &format!("{long}-agent-{end}")));
        assert_eq!(of(format!("{long}-agentx2x4z"), &two), None);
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
