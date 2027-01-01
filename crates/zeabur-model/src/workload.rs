//! Workloads as clients list them.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::kernel::object::api_group;
use crate::provenance::Provenance;
use crate::readiness::{Condition, Readiness};
use crate::source::ObjectReference;
use crate::start_command::StartCommand;

/// One pod of a workload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PodSummary {
    /// Its resource name, `projects/<project>/pods/<name>`; see [`crate::id`].
    pub id: String,
    /// The pod's name.
    pub name: String,
    /// `Pending`, `Running`, `Succeeded`, `Failed` or `Unknown`, as the kubelet reports it.
    pub phase: String,
    /// Whether every container is ready.
    pub ready: bool,
    /// Restarts, summed over its containers.
    pub restarts: i32,
    /// `fail` when it keeps failing, `ok` when ready, `idle` when it succeeded, `warn` otherwise.
    pub health: crate::Health,
    /// Its containers' names, for picking whose log to read.
    pub containers: Vec<String>,
    /// Why it is not running or not ready, as `kubectl get pods` shows it: a container's waiting
    /// reason (`CrashLoopBackOff`, `ImagePullBackOff`, `CreateContainerConfigError`), or, for a
    /// container that is not ready, why it last stopped (`OOMKilled`, `Error`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What that reason means, when Zeabur knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::PodCause>,
    /// When it was created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// The node it runs on, once scheduled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// It is being deleted (`metadata.deletionTimestamp` is set): a replica a release replaces.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub terminating: bool,
    /// Each container's state as the kubelet reports it, init containers first; empty before
    /// the kubelet reports any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub container_statuses: Vec<ContainerStatusSummary>,
    /// The Pod object.
    pub origin: ObjectReference,
}

/// One container's state in a pod [k8s-container-states].
///
/// [k8s-container-states]: https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#container-states
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ContainerStatusSummary {
    /// The container's name.
    pub name: String,
    /// An init container (including a restartable "sidecar").
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub init: bool,
    /// Whether it passes its readiness probe.
    pub ready: bool,
    /// How many times the kubelet restarted it.
    pub restarts: i32,
    /// Why it is waiting, when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<ContainerWaiting>,
    /// When the current run started, when it is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// How it ended, when it is terminated now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminated: Option<ContainerTermination>,
    /// How its previous run ended, after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_termination: Option<ContainerTermination>,
}

/// Why a container is waiting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ContainerWaiting {
    /// `CrashLoopBackOff`, `ImagePullBackOff`, `ErrImagePull`, `CreateContainerConfigError`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The kubelet's message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// How a container run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ContainerTermination {
    /// `Error`, `Completed`, `OOMKilled`, `ContainerCannotRun`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The kernel stopped it for its memory (`OOMKilled`).
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub out_of_memory: bool,
    /// The process's exit code.
    pub exit_code: i32,
    /// When it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// The container's termination message, or the runtime's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The workload kinds Zeabur projects.
///
/// Declared in alphabetical order, so the derived [`Ord`] sorts as the kind names do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum WorkloadKind {
    /// `batch/v1` `CronJob`.
    CronJob,
    /// `apps/v1` `DaemonSet`.
    DaemonSet,
    /// `apps/v1` `Deployment`.
    Deployment,
    /// `batch/v1` `Job`.
    Job,
    /// `apps/v1` `StatefulSet`.
    StatefulSet,
}

impl WorkloadKind {
    /// Every kind, in [`Ord`] order.
    pub const ALL: [Self; 5] = [
        Self::CronJob,
        Self::DaemonSet,
        Self::Deployment,
        Self::Job,
        Self::StatefulSet,
    ];

    /// The fields from a workload of this kind down to its pod template; see [`POD_TEMPLATES`].
    #[must_use]
    pub fn pod_template_path(self) -> &'static [&'static str] {
        pod_template_path(self.api_version(), self.as_str()).unwrap_or_default()
    }

    /// The kind's `apiVersion`.
    #[must_use]
    pub const fn api_version(self) -> &'static str {
        match self {
            Self::CronJob | Self::Job => "batch/v1",
            Self::DaemonSet | Self::Deployment | Self::StatefulSet => "apps/v1",
        }
    }

    /// The Kubernetes kind name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CronJob => "CronJob",
            Self::DaemonSet => "DaemonSet",
            Self::Deployment => "Deployment",
            Self::Job => "Job",
            Self::StatefulSet => "StatefulSet",
        }
    }

    /// The kind as a path segment: lower case (`deployment`); see [`crate::id`].
    #[must_use]
    pub const fn segment(self) -> &'static str {
        match self {
            Self::CronJob => "cronjob",
            Self::DaemonSet => "daemonset",
            Self::Deployment => "deployment",
            Self::Job => "job",
            Self::StatefulSet => "statefulset",
        }
    }

    /// The kind `kind` of `group`; `None` for one Zeabur does not project.
    #[must_use]
    pub fn of(group: &str, kind: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == kind && api_group(k.api_version()) == group)
    }

    /// The kind of `owner`, at any version.
    #[must_use]
    pub fn of_owner(owner: &OwnerReference) -> Option<Self> {
        Self::of(api_group(&owner.api_version), &owner.kind)
    }

    /// The kind named `text` in any case (`deployment`, `Deployment`, `DEPLOYMENT`).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(text))
    }
}

/// Where a kind keeps its pod template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PodTemplateAt {
    /// The kind's `apiVersion`.
    pub api_version: &'static str,
    /// The kind.
    pub kind: &'static str,
    /// The fields from an object of the kind down to its pod template.
    pub path: &'static [&'static str],
}

const TEMPLATE: &[&str] = &["spec", "template"];

/// The built-in kinds that hold a pod template, and where. A CronJob's is inside its Job
/// template [k8s-cronjob]; a `PodTemplate` holds it at the top [k8s-pod-template].
///
/// [k8s-cronjob]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/cron-job-v1/
/// [k8s-pod-template]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-template-v1/
pub const POD_TEMPLATES: [PodTemplateAt; 8] = [
    at("apps/v1", "DaemonSet", TEMPLATE),
    at("apps/v1", "Deployment", TEMPLATE),
    at("apps/v1", "ReplicaSet", TEMPLATE),
    at("apps/v1", "StatefulSet", TEMPLATE),
    at(
        "batch/v1",
        "CronJob",
        &["spec", "jobTemplate", "spec", "template"],
    ),
    at("batch/v1", "Job", TEMPLATE),
    at("v1", "PodTemplate", &["template"]),
    at("v1", "ReplicationController", TEMPLATE),
];

const fn at(
    api_version: &'static str,
    kind: &'static str,
    path: &'static [&'static str],
) -> PodTemplateAt {
    PodTemplateAt {
        api_version,
        kind,
        path,
    }
}

/// The fields from an object of `api_version` and `kind` down to its pod template; `None` for a
/// kind [`POD_TEMPLATES`] does not list.
#[must_use]
pub fn pod_template_path(api_version: &str, kind: &str) -> Option<&'static [&'static str]> {
    POD_TEMPLATES
        .iter()
        .find(|at| at.api_version == api_version && at.kind == kind)
        .map(|at| at.path)
}

/// Where a workload is listed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Classification {
    /// The group the group label (`zeabur.com/group`) names, else `app.kubernetes.io/part-of`.
    /// None when neither is set, or when the group label is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Ready and desired replicas (per node for a DaemonSet, completions for a Job).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Replicas {
    /// Ready (or, for a Job, succeeded) pods.
    pub ready: i32,
    /// Desired pods.
    pub desired: i32,
}

/// A workload as lists show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct WorkloadSummary {
    /// The workload's kind.
    pub kind: WorkloadKind,
    /// The workload's name.
    pub name: String,
    /// The workload's namespace.
    pub namespace: String,
    /// Its group.
    #[serde(flatten)]
    pub classification: Classification,
    /// Whether it has reached the state its spec asks for, as kstatus computes it.
    pub readiness: Readiness,
    /// Its `status.conditions`, as the controller writes them.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Ready and desired replicas; absent for a CronJob, which has no meaningful ratio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<Replicas>,
    /// The first container's image, as a quick identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// When the workload was created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// The tool that manages the workload, if any.
    pub provenance: Provenance,
    /// Its documentation, from its `org.opencontainers.image.documentation` annotation, when that
    /// is an https URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// A CronJob's schedule; absent for other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<TaskSchedule>,
    /// The workload object.
    pub origin: ObjectReference,
    /// Its `metadata.ownerReferences`.
    #[serde(default)]
    #[cfg_attr(
        feature = "openapi",
        schema(value_type = Vec<crate::object_schema::OwnerReference>)
    )]
    pub owner_references: Vec<OwnerReference>,
}

/// When a CronJob runs [k8s-cronjob].
///
/// [k8s-cronjob]: https://kubernetes.io/docs/concepts/workloads/controllers/cron-jobs/
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskSchedule {
    /// The cron expression (`spec.schedule`).
    pub cron: String,
    /// The IANA time zone of the expression (`spec.timeZone`); absent: the controller's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// The controller starts no new runs (`spec.suspend`).
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub suspended: bool,
    /// The service it was made from: its `zeabur.com/task-of` label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_of: Option<String>,
    /// What happens when a run is due while the last one still runs (`spec.concurrencyPolicy`).
    pub concurrency: TaskConcurrency,
    /// How many succeeded runs Kubernetes keeps (`spec.successfulJobsHistoryLimit`).
    pub keep_succeeded: i32,
    /// How many failed runs Kubernetes keeps (`spec.failedJobsHistoryLimit`).
    pub keep_failed: i32,
    /// What a run starts; absent when the task has several containers or runs its image's own
    /// command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<StartCommand>,
}

/// A CronJob's `concurrencyPolicy` [k8s-concurrency].
///
/// [k8s-concurrency]: https://kubernetes.io/docs/concepts/workloads/controllers/cron-jobs/#concurrency-policy
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum TaskConcurrency {
    /// Skip the new run.
    #[default]
    Forbid,
    /// Start it beside the last one.
    Allow,
    /// Stop the last one and start the new one.
    Replace,
}

impl TaskConcurrency {
    /// The value Kubernetes reads.
    #[must_use]
    pub const fn as_kubernetes(self) -> &'static str {
        match self {
            Self::Forbid => "Forbid",
            Self::Allow => "Allow",
            Self::Replace => "Replace",
        }
    }

    /// The policy of a CronJob's `spec.concurrencyPolicy`. Kubernetes reads an unset policy as
    /// `Allow`.
    #[must_use]
    pub fn from_kubernetes(value: Option<&str>) -> Self {
        match value {
            Some("Forbid") => Self::Forbid,
            Some("Replace") => Self::Replace,
            _ => Self::Allow,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{WorkloadKind, pod_template_path};

    #[test]
    fn every_workload_kind_has_a_pod_template_and_a_cronjob_keeps_it_in_its_job_template() {
        for kind in WorkloadKind::ALL {
            assert_eq!(
                kind.pod_template_path().last(),
                Some(&"template"),
                "{kind:?}"
            );
        }
        assert_eq!(
            WorkloadKind::CronJob.pod_template_path(),
            ["spec", "jobTemplate", "spec", "template"]
        );
    }

    #[test]
    fn a_kind_is_found_only_under_its_own_api_version() {
        assert_eq!(
            pod_template_path("v1", "PodTemplate"),
            Some(&["template"][..])
        );
        assert_eq!(pod_template_path("extensions/v1beta1", "Deployment"), None);
        assert_eq!(pod_template_path("v1", "Pod"), None);
    }
}
