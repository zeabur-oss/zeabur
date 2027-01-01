//! Checks that join namespace objects. Findings describe observable state, never a live probe.

use std::collections::BTreeSet;

use zeabur_graph::{controller_of, workloads};
use zeabur_model::{Citation, Fix, Gap, GapRule, Message, ObjectReference, Severity, WorkloadKind};

use crate::diagnose::traffic::{governing, matches, selector_of, written};
use crate::{Input, Rule};

pub(crate) struct Check {
    id: GapRule,
    title: &'static str,
    path: &'static str,
    inspect: fn(&Self, &Input<'_>) -> Vec<Gap>,
}

impl Rule for Check {
    fn id(&self) -> GapRule {
        self.id
    }
    fn citations(&self) -> Vec<Citation> {
        vec![Citation {
            title: self.title.to_owned(),
            url: format!("https://kubernetes.io/docs/{}/", self.path),
        }]
    }
    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        let mut gaps = (self.inspect)(self, input);
        for gap in gaps.iter_mut().filter(|gap| gap.service.is_none()) {
            gap.service = service_of(input, &gap.subject.kind, &gap.subject.name);
        }
        gaps
    }
}

impl Check {
    fn finding(&self, subject: ObjectReference, message: Message) -> Gap {
        Gap {
            rule: self.id,
            severity: Severity::Advice,
            service: None,
            message: message.with("name", &subject.name),
            subject,
            fix: Fix::Manual,
            citations: self.citations(),
        }
    }
}

fn name(meta: &k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta) -> &str {
    meta.name.as_deref().unwrap_or_default()
}

/// The id of the service whose workload is `kind/name`.
fn service_of(input: &Input<'_>, kind: &str, name: &str) -> Option<String> {
    input
        .project
        .services
        .iter()
        .find(|s| s.workload.kind.as_str() == kind && s.workload.name == name)
        .map(|s| s.id.clone())
}

pub(crate) static METRIC: Check = Check {
    id: GapRule::HpaMetric,
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: metric,
};
pub(crate) static UNMATCHED: Check = Check {
    id: GapRule::ServiceSelector,
    title: "Service",
    path: "concepts/services-networking/service",
    inspect: unmatched,
};
pub(crate) static PAUSED: Check = Check {
    id: GapRule::PausedRollout,
    title: "Deployments",
    path: "concepts/workloads/controllers/deployment",
    inspect: paused,
};
pub(crate) static LOST: Check = Check {
    id: GapRule::ClaimLost,
    title: "Persistent Volumes",
    path: "concepts/storage/persistent-volumes",
    inspect: lost,
};

/// The controller sets `ScalingActive` to `False` when it cannot compute the wanted scale, also
/// when a container sets no request to measure the use against.
fn metric(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .horizontal_pod_autoscalers
        .iter()
        .filter_map(|autoscaler| {
            let status = autoscaler.status.as_ref()?;
            if status.observed_generation.is_some()
                && status.observed_generation < autoscaler.metadata.generation
            {
                return None;
            }
            let reason = status
                .conditions
                .iter()
                .flatten()
                .filter(|c| c.type_ == "ScalingActive" && c.status == "False")
                .filter_map(|c| c.reason.as_deref())
                .find(|reason| reason.starts_with("Failed") && reason.contains("Metric"))?;
            let target = &autoscaler.spec.as_ref()?.scale_target_ref;
            let mut gap = check.finding(
                ObjectReference::object("HorizontalPodAutoscaler", name(&autoscaler.metadata)),
                Message::new("gap.metric").with("reason", reason),
            );
            gap.service = service_of(input, &target.kind, &target.name);
            Some(gap)
        })
        .collect()
}

/// A Service whose selector matches nothing. One with the name of a workload, or that gives a
/// workload's replicas their names, is in the diagnosis of that service; no other tells whose it
/// is. A controller writes the selector of a Service it owns, and can mean it to match nothing yet,
/// as `CloudNativePG` does for the read-only Service of a database with one instance.
fn unmatched(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    if !input.services_readable || input.cluster.workloads_incomplete {
        return vec![];
    }
    let snap = input.snapshot;
    let templates = workloads(snap);
    let told: BTreeSet<&str> = templates
        .iter()
        .filter(|w| !matches!(w.kind(), WorkloadKind::Job | WorkloadKind::CronJob))
        .flat_map(|w| [Some(w.name()), governing(*w)])
        .flatten()
        .collect();
    let labels: Vec<_> = templates
        .iter()
        .filter_map(|w| w.pod_template()?.metadata.as_ref()?.labels.as_ref())
        .chain(snap.pods.iter().filter_map(|p| p.metadata.labels.as_ref()))
        .collect();
    snap.services
        .iter()
        .filter(|service| !told.contains(name(&service.metadata)))
        .filter(|service| controller_of(&service.metadata).is_none())
        .filter_map(|service| Some((service, selector_of(service)?)))
        .filter(|(_, selector)| !labels.iter().any(|l| matches(selector, l)))
        .map(|(service, selector)| {
            check.finding(
                ObjectReference::field("Service", name(&service.metadata), "spec.selector".into()),
                Message::new("gap.unmatched").with("selector", written(selector)),
            )
        })
        .collect()
}

fn paused(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .deployments
        .iter()
        .filter_map(|d| {
            let spec = d.spec.as_ref()?;
            let wanted = spec.replicas.unwrap_or(1);
            let status = d.status.as_ref()?;
            if spec.paused != Some(true)
                || wanted <= 0
                || status.updated_replicas.unwrap_or(0) >= wanted
                || status.observed_generation < d.metadata.generation
            {
                return None;
            }
            Some(check.finding(
                ObjectReference::object("Deployment", name(&d.metadata)),
                Message::new("gap.paused").with("desired", wanted.to_string()),
            ))
        })
        .collect()
}

fn lost(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .persistent_volume_claims
        .iter()
        .filter(|p| p.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Lost"))
        .map(|p| {
            let mut gap = check.finding(
                ObjectReference::object("PersistentVolumeClaim", name(&p.metadata)),
                Message::new("gap.lost"),
            );
            gap.severity = Severity::Warning;
            gap
        })
        .collect()
}
