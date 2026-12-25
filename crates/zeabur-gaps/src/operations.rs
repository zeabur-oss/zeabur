//! Checks that join namespace objects. Findings describe observable state, never a live probe.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Container, PodSpec};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_graph::{Workload, workloads};
use zeabur_model::adapters::selector;
use zeabur_model::{Citation, Fix, Gap, GapRule, Message, ObjectReference, Severity};

use crate::{Input, Rule};

mod routing;
mod scaling;
mod storage;
mod templates;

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

fn running_containers(spec: &PodSpec) -> impl Iterator<Item = &Container> {
    spec.containers.iter().chain(
        spec.init_containers
            .iter()
            .flatten()
            .filter(|c| c.restart_policy.as_deref() == Some("Always")),
    )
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

pub(crate) static DENOMINATOR: Check = Check {
    id: GapRule::HpaRequests,
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::denominator,
};
pub(crate) static METRIC: Check = Check {
    id: GapRule::HpaMetric,
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::metric,
};
pub(crate) static CAPPED: Check = Check {
    id: GapRule::HpaCapped,
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::capped,
};
pub(crate) static CONFLICT: Check = Check {
    id: GapRule::HpaConflict,
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::conflict,
};
pub(crate) static BUDGET: Check = Check {
    id: GapRule::PdbHeadroom,
    title: "Pod Disruption Budgets",
    path: "tasks/run-application/configure-pdb",
    inspect: scaling::budget,
};
pub(crate) static OVERLAP: Check = Check {
    id: GapRule::PdbOverlap,
    title: "Pod Disruption Budgets",
    path: "tasks/run-application/configure-pdb",
    inspect: scaling::overlap,
};
pub(crate) static UNMATCHED: Check = Check {
    id: GapRule::ServiceSelector,
    title: "Service",
    path: "concepts/services-networking/service",
    inspect: routing::unmatched,
};
pub(crate) static MISSING: Check = Check {
    id: GapRule::IngressService,
    title: "Ingress",
    path: "concepts/services-networking/ingress",
    inspect: routing::missing,
};
pub(crate) static PORT: Check = Check {
    id: GapRule::IngressPort,
    title: "Ingress",
    path: "concepts/services-networking/ingress",
    inspect: routing::port,
};
pub(crate) static GOVERNING: Check = Check {
    id: GapRule::StatefulService,
    title: "StatefulSets",
    path: "concepts/workloads/controllers/statefulset",
    inspect: routing::governing,
};
pub(crate) static MOUNT: Check = Check {
    id: GapRule::ConfigSubpath,
    title: "ConfigMaps",
    path: "concepts/configuration/configmap",
    inspect: templates::mount,
};
pub(crate) static ROLLOUT: Check = Check {
    id: GapRule::RolloutVolume,
    title: "Persistent Volumes",
    path: "concepts/storage/persistent-volumes",
    inspect: storage::rollout,
};
pub(crate) static BINDING: Check = Check {
    id: GapRule::BindingNode,
    title: "Storage Classes",
    path: "concepts/storage/storage-classes",
    inspect: storage::binding,
};
pub(crate) static SCHEDULE: Check = Check {
    id: GapRule::CronDeadline,
    title: "CronJob",
    path: "concepts/workloads/controllers/cron-jobs",
    inspect: templates::schedule,
};
pub(crate) static PAUSED: Check = Check {
    id: GapRule::PausedRollout,
    title: "Deployments",
    path: "concepts/workloads/controllers/deployment",
    inspect: templates::paused,
};
pub(crate) static PROBE: Check = Check {
    id: GapRule::ProbePort,
    title: "Container probes",
    path: "tasks/configure-pod-container/configure-liveness-readiness-startup-probes",
    inspect: templates::probe,
};
pub(crate) static LOST: Check = Check {
    id: GapRule::ClaimLost,
    title: "Persistent Volumes",
    path: "concepts/storage/persistent-volumes",
    inspect: storage::lost,
};
