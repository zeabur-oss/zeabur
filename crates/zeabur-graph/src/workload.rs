//! The five workload kinds behind one shape.

use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::batch::v1::{CronJob, CronJobSpec, Job};
use k8s_openapi::api::core::v1::{
    Container, ContainerPort, EnvFromSource, EnvVar, PersistentVolumeClaim, PodSpec,
    PodTemplateSpec, Probe, ResourceRequirements, VolumeMount,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use serde::Serialize;
use zeabur_model::adapters::group::group_with;
use zeabur_model::adapters::{Conventions, documentation};
use zeabur_model::readiness::{self, Condition, GenericStatus, Readiness, Reason, Status};
use zeabur_model::{
    Classification, ObjectReference, Replicas, StartCommand, TaskConcurrency, TaskSchedule,
    WorkloadKind, WorkloadRef, WorkloadSummary,
};

use crate::ownership::ObjectKey;
use crate::project::provenance;
use crate::snapshot::{Snapshot, name_of};

/// One workload of a [`Snapshot`], whatever its kind.
#[derive(Debug, Clone, Copy)]
pub enum Workload<'a> {
    /// A CronJob.
    CronJob(&'a CronJob),
    /// A DaemonSet.
    DaemonSet(&'a DaemonSet),
    /// A Deployment.
    Deployment(&'a Deployment),
    /// A Job.
    Job(&'a Job),
    /// A StatefulSet.
    StatefulSet(&'a StatefulSet),
}

impl<'a> Workload<'a> {
    /// The workload's kind.
    #[must_use]
    pub const fn kind(self) -> WorkloadKind {
        match self {
            Self::CronJob(_) => WorkloadKind::CronJob,
            Self::DaemonSet(_) => WorkloadKind::DaemonSet,
            Self::Deployment(_) => WorkloadKind::Deployment,
            Self::Job(_) => WorkloadKind::Job,
            Self::StatefulSet(_) => WorkloadKind::StatefulSet,
        }
    }

    /// The workload's metadata.
    #[must_use]
    pub const fn meta(self) -> &'a ObjectMeta {
        match self {
            Self::CronJob(object) => &object.metadata,
            Self::DaemonSet(object) => &object.metadata,
            Self::Deployment(object) => &object.metadata,
            Self::Job(object) => &object.metadata,
            Self::StatefulSet(object) => &object.metadata,
        }
    }

    /// The workload's name.
    #[must_use]
    pub fn name(self) -> &'a str {
        name_of(self.meta())
    }

    /// The workload by kind and name.
    #[must_use]
    pub fn reference(self) -> WorkloadRef {
        WorkloadRef {
            kind: self.kind(),
            name: self.name().to_owned(),
        }
    }

    /// The workload's identity in an [`OwnerGraph`](crate::OwnerGraph).
    #[must_use]
    pub fn key(self) -> ObjectKey {
        match self {
            Self::CronJob(object) => ObjectKey::of(object),
            Self::DaemonSet(object) => ObjectKey::of(object),
            Self::Deployment(object) => ObjectKey::of(object),
            Self::Job(object) => ObjectKey::of(object),
            Self::StatefulSet(object) => ObjectKey::of(object),
        }
    }

    /// The pod template; one level deeper for a CronJob.
    #[must_use]
    pub fn pod_template(self) -> Option<&'a PodTemplateSpec> {
        match self {
            Self::CronJob(object) => object
                .spec
                .as_ref()
                .and_then(|spec| spec.job_template.spec.as_ref())
                .map(|spec| &spec.template),
            Self::DaemonSet(object) => object.spec.as_ref().map(|spec| &spec.template),
            Self::Deployment(object) => object.spec.as_ref().map(|spec| &spec.template),
            Self::Job(object) => object.spec.as_ref().map(|spec| &spec.template),
            Self::StatefulSet(object) => object.spec.as_ref().map(|spec| &spec.template),
        }
    }

    /// The pod selector of a Deployment, StatefulSet or DaemonSet.
    #[must_use]
    pub fn selector(self) -> Option<&'a LabelSelector> {
        match self {
            Self::DaemonSet(object) => object.spec.as_ref().map(|spec| &spec.selector),
            Self::Deployment(object) => object.spec.as_ref().map(|spec| &spec.selector),
            Self::StatefulSet(object) => object.spec.as_ref().map(|spec| &spec.selector),
            Self::CronJob(_) | Self::Job(_) => None,
        }
    }

    /// The pod spec of the template.
    #[must_use]
    pub fn pod_spec(self) -> Option<&'a PodSpec> {
        self.pod_template()
            .and_then(|template| template.spec.as_ref())
    }

    /// The claim templates of a StatefulSet; none for the other kinds.
    #[must_use]
    pub fn claim_templates(self) -> &'a [PersistentVolumeClaim] {
        let Self::StatefulSet(StatefulSet { spec, .. }) = self else {
            return &[];
        };
        let templates = (spec.as_ref()).and_then(|spec| spec.volume_claim_templates.as_deref());
        templates.unwrap_or_default()
    }

    /// The field path of the pod spec inside the workload (`spec.template.spec`).
    pub(crate) fn pod_spec_path(self) -> String {
        let mut path = self.kind().pod_template_path().join(".");
        path.push_str(".spec");
        path
    }

    /// The field `path` of this workload.
    pub(crate) fn origin(self, path: String) -> ObjectReference {
        ObjectReference::field(self.kind().as_str(), self.name(), path)
    }
}

/// The workloads of a snapshot, sorted by kind then name.
#[must_use]
pub fn workloads(snapshot: &Snapshot) -> Vec<Workload<'_>> {
    let mut out: Vec<Workload<'_>> = snapshot
        .cron_jobs
        .iter()
        .map(Workload::CronJob)
        .chain(snapshot.daemon_sets.iter().map(Workload::DaemonSet))
        .chain(snapshot.deployments.iter().map(Workload::Deployment))
        .chain(
            snapshot
                .jobs
                .iter()
                .filter(|job| {
                    !job.metadata.labels.as_ref().is_some_and(|labels| {
                        labels.contains_key(zeabur_model::kernel::names::LABEL_NOTIFICATION_TEST)
                    })
                })
                .map(Workload::Job),
        )
        .chain(snapshot.stateful_sets.iter().map(Workload::StatefulSet))
        .collect();
    out.sort_by(|a, b| (a.kind(), a.name()).cmp(&(b.kind(), b.name())));
    out
}

/// One container of a pod spec, whichever list it is in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ContainerView<'a> {
    /// The list's field name: `initContainers`, `containers` or `ephemeralContainers`.
    pub(crate) list: &'static str,
    pub(crate) name: &'a str,
    pub(crate) image: Option<&'a str>,
    pub(crate) env: &'a [EnvVar],
    pub(crate) env_from: &'a [EnvFromSource],
    pub(crate) volume_mounts: &'a [VolumeMount],
    pub(crate) command: &'a [String],
    pub(crate) args: &'a [String],
    pub(crate) resources: Option<&'a ResourceRequirements>,
    pub(crate) ports: &'a [ContainerPort],
    /// Liveness, readiness and startup, in that order.
    pub(crate) probes: [Option<&'a Probe>; 3],
}

impl ContainerView<'_> {
    fn of<'a>(list: &'static str, container: &'a Container) -> ContainerView<'a> {
        ContainerView {
            list,
            name: &container.name,
            image: container.image.as_deref(),
            env: container.env.as_deref().unwrap_or_default(),
            env_from: container.env_from.as_deref().unwrap_or_default(),
            volume_mounts: container.volume_mounts.as_deref().unwrap_or_default(),
            command: container.command.as_deref().unwrap_or_default(),
            args: container.args.as_deref().unwrap_or_default(),
            resources: container.resources.as_ref(),
            ports: container.ports.as_deref().unwrap_or_default(),
            probes: [
                container.liveness_probe.as_ref(),
                container.readiness_probe.as_ref(),
                container.startup_probe.as_ref(),
            ],
        }
    }

    /// The field path of the container inside `workload`.
    pub(crate) fn path(&self, workload: Workload<'_>) -> String {
        self.path_in(&workload.pod_spec_path())
    }

    /// The field path of the container in the pod spec at field path `base`.
    pub(crate) fn path_in(&self, base: &str) -> String {
        format!("{base}.{}[name={}]", self.list, self.name)
    }

    /// Whether this is an init container.
    pub(crate) fn is_init(&self) -> bool {
        self.list == "initContainers"
    }
}

/// Every container of a pod spec: init, regular, then ephemeral. Missing one list would leave
/// its references invisible.
pub(crate) fn containers(spec: &PodSpec) -> impl Iterator<Item = ContainerView<'_>> {
    let init = spec
        .init_containers
        .iter()
        .flatten()
        .map(|container| ContainerView::of("initContainers", container));
    let regular = spec
        .containers
        .iter()
        .map(|container| ContainerView::of("containers", container));
    let ephemeral = spec
        .ephemeral_containers
        .iter()
        .flatten()
        .map(|container| ContainerView {
            list: "ephemeralContainers",
            name: &container.name,
            image: container.image.as_deref(),
            env: container.env.as_deref().unwrap_or_default(),
            env_from: container.env_from.as_deref().unwrap_or_default(),
            volume_mounts: container.volume_mounts.as_deref().unwrap_or_default(),
            command: container.command.as_deref().unwrap_or_default(),
            args: container.args.as_deref().unwrap_or_default(),
            // Ephemeral containers may not set resources, ports or probes.
            resources: None,
            ports: &[],
            probes: [None; 3],
        });
    init.chain(regular).chain(ephemeral)
}

/// The container called `name` in the workload's pod template.
pub(crate) fn find_container<'a>(workload: Workload<'a>, name: &str) -> Option<ContainerView<'a>> {
    workload
        .pod_spec()
        .and_then(|spec| containers(spec).find(|container| container.name == name))
}

/// Where a workload is listed: the group its group label names.
#[must_use]
pub fn classify(workload: Workload<'_>) -> Classification {
    classify_with(workload, &Conventions::ZEABUR)
}

/// [`classify`] with the group label of `conventions`.
#[must_use]
pub fn classify_with(workload: Workload<'_>, conventions: &Conventions) -> Classification {
    Classification {
        group: group_with(workload.meta().labels.as_ref(), conventions).map(str::to_owned),
    }
}

/// Where a workload stands, for its [`Health`](zeabur_model::Health) and
/// [`StatusWord`](zeabur_model::StatusWord): its [`readiness()`] joined with the spec's pause,
/// suspension and replica counts. The server's own conclusion, never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Stage {
    /// Every desired replica is up to date and ready.
    Running,
    /// A rollout is under way.
    Progressing,
    /// Nothing is ready although no rollout is pending.
    Degraded,
    /// An explicitly paused rollout.
    Paused,
    /// A suspended Job or CronJob.
    Suspended,
    /// A Job that finished successfully.
    Completed,
    /// A [`stalled`] workload, or a failed Job.
    Failed,
    /// The status says too little to tell.
    Unknown,
}

/// The stage of a Deployment.
///
/// [`readiness::deployment`] decides whether it runs or failed. A Deployment that is not current
/// is degraded when no pod is ready and no rollout is under way: pods that were
/// once available have stopped serving. Otherwise it progresses.
#[must_use]
pub fn deployment_stage(deployment: &Deployment) -> Stage {
    let spec = deployment.spec.as_ref();
    if spec.and_then(|spec| spec.paused) == Some(true) {
        return Stage::Paused;
    }
    let readiness = readiness::deployment(deployment);
    if readiness.status == Status::Failed {
        return Stage::Failed;
    }
    if desired_replicas(spec.and_then(|spec| spec.replicas)) == 0 {
        return Stage::Running;
    }
    if readiness.is_current() {
        return Stage::Running;
    }
    let ready = deployment
        .status
        .as_ref()
        .and_then(|status| status.ready_replicas)
        .unwrap_or_default();
    if ready == 0 && !rolling(deployment) {
        Stage::Degraded
    } else {
        Stage::Progressing
    }
}

/// Whether a Deployment's rollout is under way: the controller has not observed the current
/// generation, or the `Progressing` condition is `True` for a reason other than
/// `NewReplicaSetAvailable`.
fn rolling(deployment: &Deployment) -> bool {
    let status = deployment.status.as_ref();
    let generation = deployment.metadata.generation.unwrap_or_default();
    let observed = status
        .and_then(|status| status.observed_generation)
        .unwrap_or_default();
    if observed < generation {
        return true;
    }
    let conditions = status.and_then(|status| status.conditions.as_deref());
    for condition in conditions.unwrap_or_default() {
        if condition.type_ == "Progressing"
            && condition.status == "True"
            && condition.reason.as_deref() != Some("NewReplicaSetAvailable")
        {
            return true;
        }
    }
    false
}

/// `spec.replicas`, which defaults to one.
fn desired_replicas(replicas: Option<i32>) -> i32 {
    replicas.unwrap_or(1)
}

/// Whether the workload is a StatefulSet or DaemonSet with the `OnDelete` update strategy: its
/// pods take a new template only when someone deletes them.
#[must_use]
pub fn on_delete(workload: Workload<'_>) -> bool {
    let strategy = match workload {
        Workload::StatefulSet(object) => object
            .spec
            .as_ref()
            .and_then(|spec| spec.update_strategy.as_ref())
            .and_then(|strategy| strategy.type_.as_deref()),
        Workload::DaemonSet(object) => object
            .spec
            .as_ref()
            .and_then(|spec| spec.update_strategy.as_ref())
            .and_then(|strategy| strategy.type_.as_deref()),
        Workload::Deployment(_) | Workload::Job(_) | Workload::CronJob(_) => None,
    };
    strategy == Some("OnDelete")
}

/// Whether every pod of the workload runs its current template and is ready.
///
/// The [`mod@readiness`] of a Deployment, StatefulSet or DaemonSet decides. An `OnDelete`
/// StatefulSet is rolled out once `status.updatedReplicas` and `status.readyReplicas` reach
/// `spec.replicas`, as its controller moves `status.currentRevision` only for `RollingUpdate`
/// ([k8s-sts-utils]). A Job or CronJob has nothing to roll out.
///
/// [k8s-sts-utils]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/pkg/controller/statefulset/stateful_set_utils.go
#[must_use]
pub fn rolled_out(workload: Workload<'_>) -> bool {
    match workload {
        Workload::Deployment(object) => readiness::deployment(object).is_current(),
        Workload::DaemonSet(object) => readiness::daemon_set(object).is_current(),
        Workload::StatefulSet(object) => {
            let readiness = readiness::stateful_set(object);
            if readiness.reason != Reason::OnDelete {
                return readiness.is_current();
            }
            let wanted = desired_replicas(object.spec.as_ref().and_then(|spec| spec.replicas));
            let updated = object
                .status
                .as_ref()
                .and_then(|status| status.updated_replicas)
                .unwrap_or_default();
            updated >= wanted
        }
        Workload::Job(_) | Workload::CronJob(_) => true,
    }
}

/// Whether the workload made no progress for its deadline.
///
/// A Deployment's controller measures `spec.progressDeadlineSeconds` and then reports
/// `ProgressDeadlineExceeded`, which fails [`readiness::deployment`]. A StatefulSet or DaemonSet
/// has no deadline, so it stalls once one of its pods has not been ready for
/// [`readiness::PROGRESS_DEADLINE`] ([`readiness::unready_past_deadline`]), whether a rollout is
/// under way or not.
#[must_use]
pub fn stalled(snapshot: &Snapshot, workload: Workload<'_>) -> bool {
    match workload {
        Workload::Deployment(object) => readiness::deployment(object).status == Status::Failed,
        Workload::StatefulSet(_) | Workload::DaemonSet(_) => snapshot.now.is_some_and(|now| {
            snapshot
                .pods
                .iter()
                .filter(|pod| crate::pods::controls(workload, &pod.metadata))
                .any(|pod| readiness::unready_past_deadline(pod, now))
        }),
        Workload::Job(_) | Workload::CronJob(_) => false,
    }
}

/// The stage of `workload` in `snapshot`.
///
/// A StatefulSet or DaemonSet fails once [`stalled`], and runs once [`rolled_out`]; with
/// `OnDelete`, once every pod is ready, whichever template it runs. One that does not run is
/// degraded with no pod ready, and progresses otherwise.
#[must_use]
pub fn stage(snapshot: &Snapshot, workload: Workload<'_>) -> Stage {
    match workload {
        Workload::Deployment(deployment) => deployment_stage(deployment),
        Workload::StatefulSet(_) | Workload::DaemonSet(_) => {
            let Some(Replicas { ready, desired }) = replicas(workload) else {
                return Stage::Unknown;
            };
            if desired == 0 {
                return if matches!(workload, Workload::StatefulSet(_)) {
                    Stage::Running
                } else {
                    Stage::Unknown
                };
            }
            if stalled(snapshot, workload) {
                return Stage::Failed;
            }
            let running = if on_delete(workload) {
                ready >= desired
            } else {
                rolled_out(workload)
            };
            if running {
                Stage::Running
            } else if ready == 0 {
                Stage::Degraded
            } else {
                Stage::Progressing
            }
        }
        Workload::Job(job) => job_stage(job),
        Workload::CronJob(cron_job) => {
            if cron_job.spec.as_ref().and_then(|spec| spec.suspend) == Some(true) {
                Stage::Suspended
            } else {
                Stage::Running
            }
        }
    }
}

/// The stage of a Job. Its `Complete` and `Failed` conditions say when it has ended
/// ([`readiness::job`]). Until then it is in progress unless suspended, also before its first
/// pod and between two tries.
fn job_stage(job: &Job) -> Stage {
    let reason = readiness::job(job).reason;
    if reason == Reason::JobComplete {
        Stage::Completed
    } else if reason == Reason::JobFailed {
        Stage::Failed
    } else if job.spec.as_ref().and_then(|spec| spec.suspend) == Some(true) {
        Stage::Suspended
    } else {
        Stage::Progressing
    }
}

/// The workload's kstatus readiness. A CronJob has no kstatus rule of its own, so the generic
/// rule reads its conditions, of which it writes none.
#[must_use]
pub fn readiness(workload: Workload<'_>) -> Readiness {
    match workload {
        Workload::Deployment(object) => readiness::deployment(object),
        Workload::StatefulSet(object) => readiness::stateful_set(object),
        Workload::DaemonSet(object) => readiness::daemon_set(object),
        Workload::Job(object) => readiness::job(object),
        Workload::CronJob(object) => {
            readiness::generic(&object.metadata, &GenericStatus::default()).readiness
        }
    }
}

/// The `status.conditions` of a workload's object, as written.
macro_rules! conditions_of {
    ($object:expr) => {
        $object
            .status
            .iter()
            .flat_map(|status| status.conditions.iter().flatten())
            .map(|condition| Condition {
                type_: condition.type_.clone(),
                status: condition.status.clone(),
                reason: condition.reason.clone(),
                message: condition.message.clone(),
                last_transition_time: condition.last_transition_time.as_ref().map(|time| time.0),
                observed_generation: None,
            })
            .collect()
    };
}

/// The workload's `status.conditions`, as its controller writes them; a CronJob has none.
#[must_use]
pub fn conditions(workload: Workload<'_>) -> Vec<Condition> {
    match workload {
        Workload::Deployment(object) => conditions_of!(object),
        Workload::StatefulSet(object) => conditions_of!(object),
        Workload::DaemonSet(object) => conditions_of!(object),
        Workload::Job(object) => conditions_of!(object),
        Workload::CronJob(_) => Vec::new(),
    }
}

/// Ready and desired pods; `None` for a CronJob, which has no meaningful ratio.
#[must_use]
pub fn replicas(workload: Workload<'_>) -> Option<Replicas> {
    match workload {
        Workload::Deployment(object) => Some(Replicas {
            ready: object
                .status
                .as_ref()
                .and_then(|status| status.ready_replicas)
                .unwrap_or_default(),
            desired: desired_replicas(object.spec.as_ref().and_then(|spec| spec.replicas)),
        }),
        Workload::StatefulSet(object) => Some(Replicas {
            ready: object
                .status
                .as_ref()
                .and_then(|status| status.ready_replicas)
                .unwrap_or_default(),
            desired: desired_replicas(object.spec.as_ref().and_then(|spec| spec.replicas)),
        }),
        Workload::DaemonSet(object) => Some(object.status.as_ref().map_or(
            Replicas {
                ready: 0,
                desired: 0,
            },
            |status| Replicas {
                ready: status.number_ready,
                desired: status.desired_number_scheduled,
            },
        )),
        Workload::Job(object) => Some(Replicas {
            ready: object
                .status
                .as_ref()
                .and_then(|status| status.succeeded)
                .unwrap_or_default(),
            desired: object
                .spec
                .as_ref()
                .and_then(|spec| spec.completions)
                .unwrap_or(1),
        }),
        Workload::CronJob(_) => None,
    }
}

/// The workload as lists show it.
#[must_use]
pub fn summarise(snapshot: &Snapshot, workload: Workload<'_>) -> WorkloadSummary {
    summarise_with(snapshot, workload, &Conventions::ZEABUR)
}

/// [`summarise`] with the group label of `conventions`.
#[must_use]
pub fn summarise_with(
    snapshot: &Snapshot,
    workload: Workload<'_>,
    conventions: &Conventions,
) -> WorkloadSummary {
    WorkloadSummary {
        kind: workload.kind(),
        name: workload.name().to_owned(),
        namespace: workload
            .meta()
            .namespace
            .clone()
            .unwrap_or_else(|| snapshot.namespace.clone()),
        classification: classify_with(workload, conventions),
        readiness: readiness(workload),
        conditions: conditions(workload),
        replicas: replicas(workload),
        image: workload
            .pod_spec()
            .and_then(|spec| spec.containers.first())
            .and_then(|container| container.image.clone()),
        created_at: workload
            .meta()
            .creation_timestamp
            .as_ref()
            .map(|time| time.0),
        provenance: provenance(workload.meta()),
        documentation: documentation(workload.meta().annotations.as_ref()).map(str::to_owned),
        schedule: schedule(workload),
        origin: ObjectReference {
            uid: workload.meta().uid.clone(),
            ..ObjectReference::object(workload.kind().as_str(), workload.name())
        },
        owner_references: workload.meta().owner_references.clone().unwrap_or_default(),
    }
}

fn schedule(workload: Workload<'_>) -> Option<TaskSchedule> {
    let Workload::CronJob(cron_job) = workload else {
        return None;
    };
    let spec = cron_job.spec.as_ref()?;
    Some(TaskSchedule {
        cron: spec.schedule.clone(),
        time_zone: spec.time_zone.clone(),
        suspended: spec.suspend.unwrap_or(false),
        task_of: cron_job
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(zeabur_model::adapters::LABEL_TASK_OF))
            .cloned(),
        concurrency: TaskConcurrency::from_kubernetes(spec.concurrency_policy.as_deref()),
        keep_succeeded: spec.successful_jobs_history_limit.unwrap_or(3),
        keep_failed: spec.failed_jobs_history_limit.unwrap_or(1),
        command: command(spec),
    })
}

/// The command of a CronJob's only container.
fn command(spec: &CronJobSpec) -> Option<StartCommand> {
    let pod = spec.job_template.spec.as_ref()?.template.spec.as_ref()?;
    let [container] = pod.containers.as_slice() else {
        return None;
    };
    StartCommand::of(
        container.command.as_deref().unwrap_or_default(),
        container.args.as_deref().unwrap_or_default(),
        container.env.as_deref().unwrap_or_default(),
        container.env_from.as_deref().unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;
    use serde_json::{Value, from_value, json};

    use super::*;

    fn typed<T: DeserializeOwned>(object: Value) -> T {
        from_value(object).unwrap()
    }

    /// A `kind` of `apiVersion` at generation 1 with `spec` and `status`.
    fn object(api_version: &str, kind: &str, spec: &Value, status: &Value) -> Value {
        let mut spec = spec.clone();
        spec["template"] = json!({});
        if kind != "Job" {
            spec["selector"] = json!({});
        }
        json!({
            "apiVersion": api_version,
            "kind": kind,
            "metadata": {"name": "web", "namespace": "p", "generation": 1},
            "spec": spec,
            "status": status,
        })
    }

    fn summary(workload: Workload<'_>) -> WorkloadSummary {
        summarise(&Snapshot::default(), workload)
    }

    fn reasons(summary: &WorkloadSummary) -> Vec<Option<&str>> {
        summary
            .conditions
            .iter()
            .map(|condition| condition.reason.as_deref())
            .collect()
    }

    fn deployment(conditions: &Value) -> Deployment {
        typed(object(
            "apps/v1",
            "Deployment",
            &json!({"replicas": 2}),
            &json!({
                "observedGeneration": 1, "replicas": 2, "updatedReplicas": 2,
                "readyReplicas": 2, "availableReplicas": 2, "conditions": conditions,
            }),
        ))
    }

    #[test]
    fn zero_replicas_are_distinct_from_a_paused_rollout() {
        use zeabur_model::StatusWord;
        let mut deploy = deployment(&json!([]));
        deploy.spec.as_mut().unwrap().replicas = Some(0);
        let mut set = stateful_set(0, &json!([]));
        set.spec.as_mut().unwrap().replicas = Some(0);
        let snapshot = Snapshot::default();
        let word = |w| crate::health::status(&summary(w), stage(&snapshot, w), &[], None).word;
        assert_eq!(word(Workload::StatefulSet(&set)), StatusWord::ScaledToZero);
        assert_eq!(
            word(Workload::Deployment(&deploy)),
            StatusWord::ScaledToZero
        );
        deploy.spec.as_mut().unwrap().paused = Some(true);
        assert_eq!(deployment_stage(&deploy), Stage::Paused);
    }

    #[test]
    fn a_deployment_sends_its_readiness_and_conditions_as_written() {
        let stuck = deployment(&json!([
            {"type": "Progressing", "status": "False", "reason": "ProgressDeadlineExceeded",
             "lastTransitionTime": "2026-12-01T00:00:00Z"},
        ]));
        let read = summary(Workload::Deployment(&stuck));
        assert_eq!(
            read.readiness,
            Readiness {
                status: Status::Failed,
                reason: Reason::ProgressDeadlineExceeded,
            }
        );
        assert_eq!(read.conditions[0].type_, "Progressing");
        assert_eq!(reasons(&read), [Some("ProgressDeadlineExceeded")]);
        assert_eq!(
            read.conditions[0].last_transition_time,
            Some("2026-12-01T00:00:00Z".parse().unwrap())
        );

        let unknown = deployment(&json!([
            {"type": "Available", "status": "True", "reason": "ANewReason"},
            {"type": "Progressing", "status": "True", "reason": "NewReplicaSetAvailable"},
        ]));
        let read = summary(Workload::Deployment(&unknown));
        assert_eq!(read.readiness.reason, Reason::Available);
        assert_eq!(
            reasons(&read),
            [Some("ANewReason"), Some("NewReplicaSetAvailable")]
        );

        // With no condition, kstatus waits for `Available`.
        let read = summary(Workload::Deployment(&deployment(&json!(null))));
        assert_eq!(read.conditions, []);
        assert_eq!(
            read.readiness,
            Readiness {
                status: Status::InProgress,
                reason: Reason::DeploymentNotAvailable,
            }
        );
    }

    fn stateful_set(ready: i32, conditions: &Value) -> StatefulSet {
        typed(object(
            "apps/v1",
            "StatefulSet",
            &json!({"replicas": 2}),
            &json!({
                "observedGeneration": 1, "replicas": 2, "readyReplicas": ready,
                "currentReplicas": 2, "updatedReplicas": 2, "currentRevision": "a",
                "updateRevision": "a", "conditions": conditions,
            }),
        ))
    }

    #[test]
    fn a_stateful_set_sends_its_readiness_and_conditions_as_written() {
        let read = summary(Workload::StatefulSet(&stateful_set(1, &json!(null))));
        assert_eq!(
            read.readiness,
            Readiness {
                status: Status::InProgress,
                reason: Reason::LessReady,
            }
        );
        assert_eq!(read.conditions, []);

        let unknown = stateful_set(
            2,
            &json!([{"type": "ANewCondition", "status": "True", "reason": "ANewReason"}]),
        );
        let read = summary(Workload::StatefulSet(&unknown));
        assert_eq!(read.readiness.reason, Reason::Available);
        assert_eq!(read.conditions[0].type_, "ANewCondition");
        assert_eq!(reasons(&read), [Some("ANewReason")]);
    }

    fn daemon_set(ready: i32, conditions: &Value) -> DaemonSet {
        typed(object(
            "apps/v1",
            "DaemonSet",
            &json!({}),
            &json!({
                "observedGeneration": 1, "desiredNumberScheduled": 2,
                "currentNumberScheduled": 2, "updatedNumberScheduled": 2, "numberAvailable": 2,
                "numberReady": ready, "numberMisscheduled": 0, "conditions": conditions,
            }),
        ))
    }

    #[test]
    fn a_daemon_set_sends_its_readiness_and_conditions_as_written() {
        let read = summary(Workload::DaemonSet(&daemon_set(1, &json!(null))));
        assert_eq!(
            read.readiness,
            Readiness {
                status: Status::InProgress,
                reason: Reason::LessReady,
            }
        );
        assert_eq!(read.conditions, []);

        let unknown = daemon_set(
            2,
            &json!([{"type": "ANewCondition", "status": "False", "reason": "ANewReason"}]),
        );
        let read = summary(Workload::DaemonSet(&unknown));
        assert_eq!(read.readiness.reason, Reason::Available);
        assert_eq!(reasons(&read), [Some("ANewReason")]);
    }

    fn job(conditions: &Value) -> Job {
        typed(object(
            "batch/v1",
            "Job",
            &json!({}),
            &json!({"startTime": "2026-12-01T00:00:00Z", "conditions": conditions}),
        ))
    }

    #[test]
    fn a_job_has_ended_only_when_its_conditions_say_so() {
        let of = |spec: Value, status: Value| {
            let job: Job = typed(object("batch/v1", "Job", &spec, &status));
            stage(&Snapshot::default(), Workload::Job(&job))
        };
        let ended = |type_: &str| json!([{"type": type_, "status": "True"}]);
        let cases = [
            ("no status yet", json!({}), json!({}), Stage::Progressing),
            (
                "between two tries",
                json!({"backoffLimit": 6}),
                json!({"startTime": "2026-12-01T00:00:00Z", "failed": 1}),
                Stage::Progressing,
            ),
            (
                "between two indexes",
                json!({"completionMode": "Indexed", "completions": 3}),
                json!({"startTime": "2026-12-01T00:00:00Z", "succeeded": 1,
                    "completedIndexes": "0"}),
                Stage::Progressing,
            ),
            (
                "succeeded while its pods end",
                json!({"completions": 1}),
                json!({"succeeded": 1, "conditions": ended("SuccessCriteriaMet")}),
                Stage::Progressing,
            ),
            (
                "failed while its pods end",
                json!({}),
                json!({"failed": 1, "conditions": ended("FailureTarget")}),
                Stage::Progressing,
            ),
            (
                "suspended",
                json!({"suspend": true}),
                json!({"failed": 1}),
                Stage::Suspended,
            ),
            (
                "complete",
                json!({}),
                json!({"conditions": ended("Complete")}),
                Stage::Completed,
            ),
            (
                "failed",
                json!({}),
                json!({"failed": 7, "conditions": ended("Failed")}),
                Stage::Failed,
            ),
        ];
        for (name, spec, status, expected) in cases {
            assert_eq!(of(spec, status), expected, "{name}");
        }
    }

    #[test]
    fn only_regular_jobs_appear_as_services() {
        let mut check = job(&json!([]));
        check.metadata.name = Some("check".into());
        check.metadata.labels = Some(std::collections::BTreeMap::from([(
            "zeabur.com/notification-test".into(),
            "ops".into(),
        )]));
        let snapshot = Snapshot {
            jobs: vec![check, job(&json!([]))],
            ..Snapshot::default()
        };
        let project = crate::project(&snapshot);
        assert!(
            project
                .services
                .iter()
                .any(|s| s.workload.kind == WorkloadKind::Job)
        );
        assert!(!project.services.iter().any(|s| s.workload.name == "check"));
    }

    #[test]
    fn a_job_sends_its_readiness_and_conditions_as_written() {
        let failed = job(&json!([
            {"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"},
        ]));
        let read = summary(Workload::Job(&failed));
        assert_eq!(
            read.readiness,
            Readiness {
                status: Status::Failed,
                reason: Reason::JobFailed,
            }
        );
        assert_eq!(reasons(&read), [Some("BackoffLimitExceeded")]);

        // kstatus reads the type, so a reason Zeabur does not know still fails the Job.
        let unknown = job(&json!([{"type": "Failed", "status": "True", "reason": "ANewReason"}]));
        let read = summary(Workload::Job(&unknown));
        assert_eq!(read.readiness.reason, Reason::JobFailed);
        assert_eq!(reasons(&read), [Some("ANewReason")]);

        let read = summary(Workload::Job(&job(&json!(null))));
        assert_eq!(read.conditions, []);
        assert_eq!(
            read.readiness,
            Readiness {
                status: Status::Current,
                reason: Reason::JobRunning,
            }
        );
    }
}
