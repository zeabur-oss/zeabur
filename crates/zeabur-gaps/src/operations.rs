//! Checks that join namespace objects. Findings describe observable state, never a live probe.

use zeabur_graph::{Workload, workloads};
use zeabur_model::{Citation, Fix, Gap, GapRule, Message, ObjectReference, Severity};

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

fn workload_gap(check: &Check, w: Workload<'_>, message: Message) -> Gap {
    check.finding(
        ObjectReference::object(w.kind().as_str(), w.name()),
        message,
    )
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
pub(crate) static GOVERNING: Check = Check {
    id: GapRule::StatefulService,
    title: "StatefulSets",
    path: "concepts/workloads/controllers/statefulset",
    inspect: governing,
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

fn unmatched(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    if !input.services_readable || input.cluster.workloads_incomplete {
        return vec![];
    }
    let snap = input.snapshot;
    let templates = workloads(snap);
    let labels: Vec<_> = templates
        .iter()
        .filter_map(|w| w.pod_template()?.metadata.as_ref()?.labels.as_ref())
        .chain(snap.pods.iter().filter_map(|p| p.metadata.labels.as_ref()))
        .collect();
    let mut out = Vec::new();
    for svc in &snap.services {
        let Some(spec) = &svc.spec else { continue };
        let Some(sel) = spec.selector.as_ref().filter(|s| !s.is_empty()) else {
            continue;
        };
        if spec.type_.as_deref() == Some("ExternalName")
            || labels
                .iter()
                .any(|l| sel.iter().all(|(k, v)| l.get(k) == Some(v)))
        {
            continue;
        }
        let required = sel
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(check.finding(
            ObjectReference::field("Service", name(&svc.metadata), "spec.selector".into()),
            Message::new("gap.unmatched").with("selector", required),
        ));
    }
    out
}

fn governing(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    if !input.services_readable {
        return vec![];
    }
    input
        .snapshot
        .stateful_sets
        .iter()
        .filter_map(|sts| {
            let spec = sts.spec.as_ref()?;
            // The Service gives each replica an address for the others. One alone needs none.
            if spec.replicas.unwrap_or(1) < 2 {
                return None;
            }
            let target = spec.service_name.as_deref().filter(|n| !n.is_empty())?;
            if input
                .snapshot
                .services
                .iter()
                .any(|s| name(&s.metadata) == target)
            {
                return None;
            }
            Some(check.finding(
                ObjectReference::object("StatefulSet", name(&sts.metadata)),
                Message::new("gap.governing").with("backend", target),
            ))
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
            Some(workload_gap(
                check,
                Workload::Deployment(d),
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
