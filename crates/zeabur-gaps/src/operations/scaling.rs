//! Autoscaler and disruption-budget checks.
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler as Hpa;
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;

use super::{
    BTreeMap, BTreeSet, Check, Gap, Input, Message, ObjectReference, name, running_containers,
    selector, workloads,
};

fn hpa(h: &Hpa) -> ObjectReference {
    ObjectReference::object("HorizontalPodAutoscaler", name(&h.metadata))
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

/// The id of the service that has a pod for which `matches` is true.
fn service_with_pod(input: &Input<'_>, matches: impl Fn(&str) -> bool) -> Option<String> {
    input
        .project
        .services
        .iter()
        .find(|s| s.pods.iter().any(|pod| matches(&pod.name)))
        .map(|s| s.id.clone())
}

pub(super) fn denominator(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    let mut out = Vec::new();
    let all = workloads(input.snapshot);
    for h in &input.snapshot.horizontal_pod_autoscalers {
        let Some(spec) = &h.spec else { continue };
        let target = &spec.scale_target_ref;
        if !target
            .api_version
            .as_deref()
            .is_some_and(|v| v.starts_with("apps/"))
        {
            continue;
        }
        let Some(w) = all
            .iter()
            .find(|w| w.kind().as_str() == target.kind && w.name() == target.name)
        else {
            continue;
        };
        let Some(template) = w.pod_spec() else {
            continue;
        };
        let service = input
            .project
            .services
            .iter()
            .find(|s| s.workload.name == target.name && s.workload.kind == w.kind());
        let live: Vec<_> = input
            .snapshot
            .pods
            .iter()
            .filter(|p| {
                service.is_some_and(|s| {
                    s.pods
                        .iter()
                        .any(|x| !x.terminating && x.name == name(&p.metadata))
                })
            })
            .filter_map(|p| p.spec.as_ref())
            .collect();
        let mut absent = BTreeSet::new();
        for metric in spec.metrics.iter().flatten() {
            let (resource, goal, only) = match metric.type_.as_str() {
                "Resource" => {
                    let Some(r) = &metric.resource else { continue };
                    (&r.name, &r.target, None)
                }
                "ContainerResource" => {
                    let Some(r) = &metric.container_resource else {
                        continue;
                    };
                    (&r.name, &r.target, Some(&r.container))
                }
                _ => continue,
            };
            if goal.type_ != "Utilization" || !matches!(resource.as_str(), "cpu" | "memory") {
                continue;
            }
            let specs = if live.is_empty() {
                std::slice::from_ref(&template)
            } else {
                live.as_slice()
            };
            for pod in specs {
                for c in running_containers(pod) {
                    if only.is_some_and(|n| *n != c.name) {
                        continue;
                    }
                    if c.resources
                        .as_ref()
                        .and_then(|r| r.requests.as_ref())
                        .is_none_or(|m| !m.contains_key(resource))
                    {
                        absent.insert(format!("{}: requests.{resource}", c.name));
                    }
                }
            }
        }
        if !absent.is_empty() {
            let mut gap = check.finding(
                hpa(h),
                Message::new("gap.denominator")
                    .with("target", &target.name)
                    .with("missing", absent.into_iter().collect::<Vec<_>>().join(", ")),
            );
            gap.service = service.map(|s| s.id.clone());
            out.push(gap);
        }
    }
    out
}

fn conditions(check: &Check, input: &Input<'_>, limited: bool) -> Vec<Gap> {
    input
        .snapshot
        .horizontal_pod_autoscalers
        .iter()
        .filter_map(|h| {
            let status = h.status.as_ref()?;
            if status.observed_generation < h.metadata.generation
                && status.observed_generation.is_some()
            {
                return None;
            }
            let condition = status.conditions.as_ref()?.iter().find(|c| {
                let reason = c.reason.as_deref().unwrap_or_default();
                if limited {
                    c.type_ == "ScalingLimited" && c.status == "True" && reason == "TooManyReplicas"
                } else {
                    c.type_ == "ScalingActive"
                        && c.status == "False"
                        && reason.starts_with("Failed")
                        && reason.contains("Metric")
                }
            })?;
            let message = if limited {
                Message::new("gap.capped").with("max", h.spec.as_ref()?.max_replicas.to_string())
            } else {
                Message::new("gap.metric").with("reason", condition.reason.as_ref()?)
            };
            let target = &h.spec.as_ref()?.scale_target_ref;
            let mut gap = check.finding(hpa(h), message);
            gap.service = service_of(input, &target.kind, &target.name);
            Some(gap)
        })
        .collect()
}

pub(super) fn metric(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    conditions(check, input, false)
}
pub(super) fn capped(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    conditions(check, input, true)
}

pub(super) fn conflict(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    let mut by_target = BTreeMap::new();
    for h in &input.snapshot.horizontal_pod_autoscalers {
        let Some(spec) = &h.spec else { continue };
        let t = &spec.scale_target_ref;
        let group = t
            .api_version
            .as_deref()
            .and_then(|v| v.split_once('/'))
            .map_or("", |(g, _)| g);
        by_target
            .entry((group, &t.kind, &t.name))
            .or_insert_with(Vec::new)
            .push(name(&h.metadata));
    }
    by_target
        .into_iter()
        .filter(|(_, names)| names.len() > 1)
        .map(|((_, kind, target), mut names)| {
            names.sort_unstable();
            let mut gap = check.finding(
                ObjectReference::object(kind, target),
                Message::new("gap.conflict").with("autoscalers", names.join(", ")),
            );
            gap.service = service_of(input, kind, target);
            gap
        })
        .collect()
}

/// Whether the budget's selector matches the pod.
fn covers(budget: &PodDisruptionBudget, pod: &Pod) -> bool {
    let selector = budget.spec.as_ref().and_then(|s| s.selector.as_ref());
    let empty = BTreeMap::new();
    selector.is_some_and(|selector| {
        selector::matches(selector, pod.metadata.labels.as_ref().unwrap_or(&empty))
    })
}

pub(super) fn budget(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .pod_disruption_budgets
        .iter()
        .filter_map(|p| {
            let s = p.status.as_ref()?;
            if s.observed_generation != p.metadata.generation
                || s.observed_generation.is_none()
                || s.disruptions_allowed != 0
                || s.expected_pods <= 0
                || s.current_healthy != s.expected_pods
                || s.desired_healthy < s.expected_pods
            {
                return None;
            }
            let mut gap = check.finding(
                ObjectReference::object("PodDisruptionBudget", name(&p.metadata)),
                Message::new("gap.budget").with("count", s.expected_pods.to_string()),
            );
            let covered: BTreeSet<_> = input
                .snapshot
                .pods
                .iter()
                .filter(|pod| covers(p, pod))
                .map(|pod| name(&pod.metadata))
                .collect();
            gap.service = service_with_pod(input, |pod| covered.contains(pod));
            Some(gap)
        })
        .collect()
}
pub(super) fn overlap(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    let mut seen = BTreeSet::new();
    input
        .snapshot
        .pods
        .iter()
        .filter_map(|p| {
            if p.metadata.deletion_timestamp.is_some()
                || matches!(
                    p.status.as_ref()?.phase.as_deref(),
                    Some("Failed" | "Succeeded")
                )
            {
                return None;
            }
            let mut budgets: Vec<_> = input
                .snapshot
                .pod_disruption_budgets
                .iter()
                .filter(|b| covers(b, p))
                .map(|b| name(&b.metadata))
                .collect();
            if budgets.len() < 2 {
                return None;
            }
            budgets.sort_unstable();
            let list = budgets.join(", ");
            if !seen.insert(list.clone()) {
                return None;
            }
            let mut gap = check.finding(
                ObjectReference::object("Pod", name(&p.metadata)),
                Message::new("gap.overlap").with("budgets", list),
            );
            gap.service = service_with_pod(input, |pod| pod == name(&p.metadata));
            Some(gap)
        })
        .collect()
}
