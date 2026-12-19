//! Checks that join namespace objects. Findings describe observable state, never a live probe.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Container, PodSpec};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_graph::{Workload, workloads};
use zeabur_model::adapters::selector;
use zeabur_model::{Citation, Fix, FixKind, Gap, Message, ObjectReference, Severity};

use crate::{Input, Rule};

mod routing;
mod scaling;
mod storage;
mod templates;

pub(crate) struct Check {
    id: &'static str,
    title: &'static str,
    path: &'static str,
    inspect: fn(&Self, &Input<'_>) -> Vec<Gap>,
}

impl Rule for Check {
    fn id(&self) -> &'static str {
        self.id
    }
    fn citations(&self) -> Vec<Citation> {
        vec![Citation {
            title: self.title.to_owned(),
            url: format!("https://kubernetes.io/docs/{}/", self.path),
        }]
    }
    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        (self.inspect)(self, input)
    }
}

impl Check {
    fn finding(&self, subject: ObjectReference, message: Message) -> Gap {
        Gap {
            rule: self.id.to_owned(),
            severity: Severity::Advice,
            service: None,
            message: message.with("name", &subject.name),
            subject,
            fix: Fix::new(FixKind::Manual, self.id),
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

fn workload_gap(check: &Check, w: Workload<'_>, message: Message, input: &Input<'_>) -> Gap {
    let mut gap = check.finding(
        ObjectReference::object(w.kind().as_str(), w.name()),
        message,
    );
    gap.service = input
        .project
        .services
        .iter()
        .find(|s| s.workload.kind == w.kind() && s.workload.name == w.name())
        .map(|s| s.id.clone());
    gap
}

pub(crate) static DENOMINATOR: Check = Check {
    id: "hpa-requests",
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::denominator,
};
pub(crate) static METRIC: Check = Check {
    id: "hpa-metric",
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::metric,
};
pub(crate) static CAPPED: Check = Check {
    id: "hpa-capped",
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::capped,
};
pub(crate) static CONFLICT: Check = Check {
    id: "hpa-conflict",
    title: "Horizontal Pod Autoscaling",
    path: "tasks/run-application/horizontal-pod-autoscale",
    inspect: scaling::conflict,
};
pub(crate) static BUDGET: Check = Check {
    id: "pdb-headroom",
    title: "Pod Disruption Budgets",
    path: "tasks/run-application/configure-pdb",
    inspect: scaling::budget,
};
pub(crate) static OVERLAP: Check = Check {
    id: "pdb-overlap",
    title: "Pod Disruption Budgets",
    path: "tasks/run-application/configure-pdb",
    inspect: scaling::overlap,
};
pub(crate) static UNMATCHED: Check = Check {
    id: "service-selector",
    title: "Service",
    path: "concepts/services-networking/service",
    inspect: routing::unmatched,
};
pub(crate) static MISSING: Check = Check {
    id: "ingress-service",
    title: "Ingress",
    path: "concepts/services-networking/ingress",
    inspect: routing::missing,
};
pub(crate) static PORT: Check = Check {
    id: "ingress-port",
    title: "Ingress",
    path: "concepts/services-networking/ingress",
    inspect: routing::port,
};
pub(crate) static GOVERNING: Check = Check {
    id: "stateful-service",
    title: "StatefulSets",
    path: "concepts/workloads/controllers/statefulset",
    inspect: routing::governing,
};
pub(crate) static ENV: Check = Check {
    id: "config-env",
    title: "ConfigMaps",
    path: "concepts/configuration/configmap",
    inspect: templates::env,
};
pub(crate) static MOUNT: Check = Check {
    id: "config-subpath",
    title: "ConfigMaps",
    path: "concepts/configuration/configmap",
    inspect: templates::mount,
};
pub(crate) static ROLLOUT: Check = Check {
    id: "rollout-volume",
    title: "Persistent Volumes",
    path: "concepts/storage/persistent-volumes",
    inspect: storage::rollout,
};
pub(crate) static BINDING: Check = Check {
    id: "binding-node",
    title: "Storage Classes",
    path: "concepts/storage/storage-classes",
    inspect: storage::binding,
};
pub(crate) static SCHEDULE: Check = Check {
    id: "cron-deadline",
    title: "CronJob",
    path: "concepts/workloads/controllers/cron-jobs",
    inspect: templates::schedule,
};
pub(crate) static PAUSED: Check = Check {
    id: "paused-rollout",
    title: "Deployments",
    path: "concepts/workloads/controllers/deployment",
    inspect: templates::paused,
};
pub(crate) static PROBE: Check = Check {
    id: "probe-port",
    title: "Container probes",
    path: "tasks/configure-pod-container/configure-liveness-readiness-startup-probes",
    inspect: templates::probe,
};
pub(crate) static LOST: Check = Check {
    id: "claim-lost",
    title: "Persistent Volumes",
    path: "concepts/storage/persistent-volumes",
    inspect: storage::lost,
};
