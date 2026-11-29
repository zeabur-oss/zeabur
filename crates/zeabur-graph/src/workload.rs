//! The five workload kinds behind one shape.

use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    Container, ContainerPort, EnvFromSource, EnvVar, PodSpec, PodTemplateSpec, Probe,
    ResourceRequirements, VolumeMount,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use zeabur_model::adapters::group::{
    DATABASES_GROUP, OPERATORS_GROUP, explicit_group_with, resolve_group_with,
};
use zeabur_model::adapters::operators::{database_cluster, is_operator};
use zeabur_model::adapters::provenance::TEMPLATE_LABEL;
use zeabur_model::adapters::{Conventions, label};
use zeabur_model::readiness::{self, Reason, Status};
use zeabur_model::{
    Classification, ManagedBy, Origin, Phase, Replicas, TaskConcurrency, TaskSchedule,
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

    /// The field path of the pod spec inside the workload (`spec.template.spec`).
    pub(crate) fn pod_spec_path(self) -> String {
        let mut path = self.kind().pod_template_path().join(".");
        path.push_str(".spec");
        path
    }

    /// The field `path` of this workload.
    pub(crate) fn origin(self, path: String) -> Origin {
        Origin::field(self.kind().as_str(), self.name(), path)
    }
}

/// The workloads of a snapshot, sorted by kind then name.
///
/// A Job whose controller is a CronJob is one of its runs, not a workload of its own: listing it
/// would show every scheduled task twice. A Job a Zeabur Builder `BuildRun` controls is a build,
/// shown with the service it builds for.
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
                .filter(|job| !controlled_by(&job.metadata, "CronJob") && !built(&job.metadata))
                .map(Workload::Job),
        )
        .chain(snapshot.stateful_sets.iter().map(Workload::StatefulSet))
        .collect();
    out.sort_by(|a, b| (a.kind(), a.name()).cmp(&(b.kind(), b.name())));
    out
}

/// Whether the object's controller owner reference is of `kind`.
fn controlled_by(meta: &ObjectMeta, kind: &str) -> bool {
    zeabur_model::adapters::controller_of(meta).is_some_and(|owner| owner.kind == kind)
}

/// Whether a Zeabur Builder `BuildRun` controls the object.
fn built(meta: &ObjectMeta) -> bool {
    zeabur_model::adapters::controller_of(meta).is_some_and(|owner| {
        owner.kind == "BuildRun" && owner.api_version.starts_with("builder.zeabur.com/")
    })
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
        format!(
            "{}.{}[name={}]",
            workload.pod_spec_path(),
            self.list,
            self.name
        )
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

/// Where a workload is listed and under which name.
///
/// A workload a database operator controls belongs to that database: it records the managing
/// resource, is shown under the cluster's name when it holds the data, and goes to the
/// `databases` group. An operator's own Deployment goes to `operators`. The explicit group
/// label wins over both; otherwise the labels decide
/// ([`resolve_group`](zeabur_model::adapters::group::resolve_group)).
#[must_use]
pub fn classify(workload: Workload<'_>) -> Classification {
    classify_with(workload, &Conventions::ZEABUR)
}

/// [`classify`] with the group label of `conventions`.
#[must_use]
pub fn classify_with(workload: Workload<'_>, conventions: &Conventions) -> Classification {
    let meta = workload.meta();
    let labels = meta.labels.as_ref();
    let explicit = explicit_group_with(labels, conventions);
    if let Some(cluster) = database_cluster(meta) {
        return Classification {
            group: explicit.unwrap_or(DATABASES_GROUP).to_owned(),
            grouped: explicit.is_some(),
            display_name: cluster.holds_data.then(|| cluster.name.to_owned()),
            managed_by: Some(ManagedBy {
                kind: cluster.kind.to_owned(),
                name: cluster.name.to_owned(),
                engine: Some(cluster.engine.as_str().to_owned()),
            }),
        };
    }
    let operator = explicit.is_none()
        && matches!(workload, Workload::Deployment(_))
        && is_operator(
            labels,
            workload
                .pod_template()
                .and_then(|template| template.metadata.as_ref())
                .and_then(|meta| meta.labels.as_ref()),
        );
    Classification {
        group: if operator {
            OPERATORS_GROUP
        } else {
            resolve_group_with(labels, conventions)
        }
        .to_owned(),
        grouped: explicit.is_some(),
        display_name: None,
        managed_by: None,
    }
}

/// The phase of a Deployment.
///
/// [`readiness::deployment`] decides whether it runs or failed. A Deployment that is not current
/// is degraded when no pod is ready and no rollout is under way: pods that were
/// once available have stopped serving. Otherwise it progresses.
#[must_use]
pub fn deployment_phase(deployment: &Deployment) -> Phase {
    let spec = deployment.spec.as_ref();
    if spec.and_then(|spec| spec.paused) == Some(true) {
        return Phase::Paused;
    }
    let readiness = readiness::deployment(deployment);
    if readiness.status == Status::Failed {
        return Phase::Failed;
    }
    if desired_replicas(spec.and_then(|spec| spec.replicas)) == 0 {
        return Phase::Paused;
    }
    if readiness.is_current() {
        return Phase::Running;
    }
    let ready = deployment
        .status
        .as_ref()
        .and_then(|status| status.ready_replicas)
        .unwrap_or_default();
    if ready == 0 && !rolling(deployment) {
        Phase::Degraded
    } else {
        Phase::Progressing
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
/// The [`readiness`] of a Deployment, StatefulSet or DaemonSet decides. An `OnDelete` StatefulSet
/// is rolled out once `status.updatedReplicas` and `status.readyReplicas` reach `spec.replicas`, as
/// its controller moves `status.currentRevision` only for `RollingUpdate` ([k8s-sts-utils]). A Job
/// or CronJob has nothing to roll out.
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
            let status = object.status.as_ref();
            let updated = status
                .and_then(|status| status.updated_replicas)
                .unwrap_or_default();
            let ready = status
                .and_then(|status| status.ready_replicas)
                .unwrap_or_default();
            updated >= wanted && ready >= wanted
        }
        Workload::Job(_) | Workload::CronJob(_) => true,
    }
}

/// The workload's phase.
///
/// A StatefulSet or DaemonSet runs once [`rolled_out`]; with `OnDelete`, once every pod is ready,
/// whichever template it runs. One that does not run is degraded with no pod ready, and
/// progresses otherwise. A StatefulSet scaled to zero is paused.
#[must_use]
pub fn phase(workload: Workload<'_>) -> Phase {
    match workload {
        Workload::Deployment(deployment) => deployment_phase(deployment),
        Workload::StatefulSet(_) | Workload::DaemonSet(_) => {
            let Some(Replicas { ready, desired }) = replicas(workload) else {
                return Phase::Unknown;
            };
            if desired == 0 {
                return if matches!(workload, Workload::StatefulSet(_)) {
                    Phase::Paused
                } else {
                    Phase::Unknown
                };
            }
            let running = if on_delete(workload) {
                ready >= desired
            } else {
                rolled_out(workload)
            };
            if running {
                Phase::Running
            } else if ready == 0 {
                Phase::Degraded
            } else {
                Phase::Progressing
            }
        }
        Workload::Job(job) => job_phase(job),
        Workload::CronJob(cron_job) => {
            if cron_job.spec.as_ref().and_then(|spec| spec.suspend) == Some(true) {
                Phase::Suspended
            } else {
                Phase::Running
            }
        }
    }
}

/// The phase of a Job: [`readiness::job`] and its pod counts.
fn job_phase(job: &Job) -> Phase {
    let status = job.status.as_ref();
    let count = |field: fn(&k8s_openapi::api::batch::v1::JobStatus) -> Option<i32>| {
        status.and_then(field).unwrap_or_default()
    };
    let desired = job
        .spec
        .as_ref()
        .and_then(|spec| spec.completions)
        .unwrap_or(1);
    let readiness = readiness::job(job);
    if job.spec.as_ref().and_then(|spec| spec.suspend) == Some(true) {
        Phase::Suspended
    } else if readiness.reason == Reason::JobComplete || count(|status| status.succeeded) >= desired
    {
        Phase::Completed
    } else if readiness.status == Status::Failed {
        Phase::Failed
    } else if count(|status| status.active) > 0 {
        Phase::Progressing
    } else if count(|status| status.failed) > 0 {
        Phase::Failed
    } else {
        Phase::Unknown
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
        phase: phase(workload),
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
        template: label(workload.meta().labels.as_ref(), TEMPLATE_LABEL).map(str::to_owned),
        schedule: schedule(workload),
        origin: Origin::object(workload.kind().as_str(), workload.name()),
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
        last_scheduled_at: cron_job
            .status
            .as_ref()
            .and_then(|s| s.last_schedule_time.as_ref())
            .map(|time| time.0),
        task_of: cron_job
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(zeabur_model::adapters::LABEL_TASK_OF))
            .cloned(),
        concurrency: TaskConcurrency::from_kubernetes(spec.concurrency_policy.as_deref()),
        keep_succeeded: spec.successful_jobs_history_limit.unwrap_or(3),
        keep_failed: spec.failed_jobs_history_limit.unwrap_or(1),
        command: shell_command(cron_job),
    })
}

/// The command of a CronJob whose only container runs `/bin/sh -c <command>`.
fn shell_command(cron_job: &CronJob) -> Option<String> {
    let pod = cron_job
        .spec
        .as_ref()?
        .job_template
        .spec
        .as_ref()?
        .template
        .spec
        .as_ref()?;
    let [container] = pod.containers.as_slice() else {
        return None;
    };
    if container.args.as_ref().is_some_and(|a| !a.is_empty()) {
        return None;
    }
    match container.command.as_deref()? {
        [shell, flag, command] if shell == "/bin/sh" && flag == "-c" => Some(command.clone()),
        _ => None,
    }
}
