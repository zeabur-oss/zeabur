//! How far a service's rollout has come: the new release's pods against the old ones, and whether
//! it is done, still going, or stuck and why. Clients poll it, as they poll everything else.
//!
//! # Done
//!
//! A rollout is done once `zeabur_graph::rolled_out` says so: kstatus for a Deployment,
//! StatefulSet (rolling or partitioned) or DaemonSet, and every replica updated and ready for an
//! `OnDelete` StatefulSet. A Deployment is done only when no old replica is left.
//!
//! # Stuck
//!
//! A [stalled](zeabur_graph::stalled) workload is stuck: a Deployment past its
//! `progressDeadlineSeconds`, or a StatefulSet or DaemonSet with a pod not ready for ten minutes,
//! whether a rollout is under way or not.
//! So is a Deployment that reports `ReplicaFailure` (a pod the quota refused)
//! [k8s-deployment-failed]. Any workload is stuck once a new pod is in a state it does not leave
//! alone: a crash loop, out of memory, an
//! image that cannot be pulled, no node with room, a quota, a missing ConfigMap or Secret, a run
//! that failed. The reason is the service's diagnosis of those pods. A failing readiness probe is
//! reported but does not make it stuck: a pod that starts slowly passes in the end.
//!
//! A stuck rollout can return to the last older release without a placeholder image.
//!
//! [k8s-deployment-failed]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#failed-deployment

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::{Snapshot, Workload};
use zeabur_kube::k8s_openapi::api::apps::v1::{DeploymentCondition, ReplicaSet};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_model::kernel::object::owned_by;
use zeabur_model::{
    Diagnosis, DiagnosisKind, Message, ObjectReference, WorkloadKind, WorkloadRef, id,
};
use zeabur_plan::{Change, PlanRequest, Release};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::not_found;
use crate::timeline::history;

/// Where a rollout stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RolloutStatus {
    /// New pods are being started or old ones stopped.
    Progressing,
    /// Every pod runs the current release and is available.
    Done,
    /// It will not finish by itself; see `reason`.
    Stuck,
    /// The Deployment is paused (`spec.paused`).
    Paused,
    /// A StatefulSet or DaemonSet with `OnDelete`: its pods change only when they are deleted.
    WaitsForDeletion,
}

/// Why a rollout is stuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StuckReason {
    /// A new pod's container keeps exiting.
    CrashLoop,
    /// A new pod's container was killed for memory.
    OutOfMemory,
    /// A new pod's image cannot be pulled.
    ImagePull,
    /// No node has room for a new pod, or none matches its placement.
    Unschedulable,
    /// A `ResourceQuota` refuses the new pods.
    Quota,
    /// A ConfigMap or Secret a new pod needs is missing.
    ConfigMissing,
    /// A new pod's run failed.
    RunFailed,
    /// Pod Security keeps a new pod from running.
    PodSecurity,
    /// The Deployment's `progressDeadlineSeconds` passed.
    DeadlineExceeded,
    /// A pod of the StatefulSet or DaemonSet has not been ready for ten minutes.
    NotReady,
    /// The Deployment's controller could not create a pod (`ReplicaFailure`).
    ReplicaFailure,
}

/// What a page says of a release, beside what is wrong with the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RolloutNews {
    /// It is under way, and nothing the service runs is wrong.
    UnderWay,
    /// It waits until the service's first problem is gone.
    Waits,
    /// It is a Deployment's, and does not finish by itself.
    Stuck,
    /// A pod of the StatefulSet or DaemonSet has not been ready for ten minutes.
    NotReady,
}

/// How far a service's rollout has come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RolloutProgress {
    /// `projects/<project>/services/<kind>/<name>/rollout`.
    pub id: String,
    /// The workload.
    pub workload: WorkloadRef,
    /// Where it stands.
    pub status: RolloutStatus,
    /// `rollout.<progressing|done|paused|waitsForDeletion>` or `rollout.stuck.<reason>`.
    pub message: Message,
    /// Why it is stuck.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<StuckReason>,
    /// The release it rolls out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<i64>,
    /// The pods it should have (nodes, for a DaemonSet).
    pub desired: i32,
    /// Pods of the new release.
    pub updated: i32,
    /// Of those, ready.
    pub updated_ready: i32,
    /// Pods of earlier releases still there.
    pub old: i32,
    /// What to say of it; absent when it is done, no replica is wanted, or a problem of the
    /// service is not about a release under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub news: Option<RolloutNews>,
    /// The diagnoses of the new pods.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnoses: Vec<Diagnosis>,
    /// The status fields it rests on.
    pub evidence: Vec<ObjectReference>,
    /// The changes that return to the release before, to send to `plan`; while it is not done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback: Option<PlanRequest>,
    /// Reads the person was refused.
    pub errors: Vec<Status>,
}

/// The condition of `type_` of a Deployment.
fn deployment_condition<'a>(
    workload: Workload<'a>,
    type_: &str,
) -> Option<&'a DeploymentCondition> {
    let Workload::Deployment(deployment) = workload else {
        return None;
    };
    let conditions = deployment.status.as_ref()?.conditions.as_deref()?;
    conditions.iter().find(|condition| condition.type_ == type_)
}

const fn stuck_by(kind: DiagnosisKind) -> Option<StuckReason> {
    match kind {
        DiagnosisKind::CrashLoop => Some(StuckReason::CrashLoop),
        DiagnosisKind::OutOfMemory => Some(StuckReason::OutOfMemory),
        DiagnosisKind::ImagePull => Some(StuckReason::ImagePull),
        DiagnosisKind::Unschedulable => Some(StuckReason::Unschedulable),
        DiagnosisKind::QuotaBlocked => Some(StuckReason::Quota),
        DiagnosisKind::ConfigMissing => Some(StuckReason::ConfigMissing),
        DiagnosisKind::RunFailed => Some(StuckReason::RunFailed),
        DiagnosisKind::PodSecurity => Some(StuckReason::PodSecurity),
        DiagnosisKind::ProbeFailure
        | DiagnosisKind::WrongPort
        | DiagnosisKind::Unreachable
        | DiagnosisKind::RouteNotAccepted
        | DiagnosisKind::Domain
        | DiagnosisKind::BuildFailed
        | DiagnosisKind::ComponentDown
        | DiagnosisKind::NodeNotReady
        | DiagnosisKind::NodeMemoryPressure
        | DiagnosisKind::NodeDiskPressure
        | DiagnosisKind::NodeNetworkUnavailable
        | DiagnosisKind::NodeMemoryFull
        | DiagnosisKind::NodeDiskFull
        | DiagnosisKind::NodePidPressure
        | DiagnosisKind::Unexplained => None,
    }
}

const fn reason_key(reason: StuckReason) -> &'static str {
    match reason {
        StuckReason::CrashLoop => "crashLoop",
        StuckReason::OutOfMemory => "outOfMemory",
        StuckReason::ImagePull => "imagePull",
        StuckReason::Unschedulable => "unschedulable",
        StuckReason::Quota => "quota",
        StuckReason::ConfigMissing => "configMissing",
        StuckReason::RunFailed => "runFailed",
        StuckReason::PodSecurity => "podSecurity",
        StuckReason::DeadlineExceeded => "deadlineExceeded",
        StuckReason::NotReady => "notReady",
        StuckReason::ReplicaFailure => "replicaFailure",
    }
}

/// The pods of `release`, the current one, by name.
fn pods_of_release(kind: WorkloadKind, release: &Release, pods: &[Pod]) -> Vec<String> {
    pods.iter()
        .filter(|pod| match kind {
            WorkloadKind::Deployment => zeabur_graph::OwnerGraph::references(&pod.metadata)
                .iter()
                .any(|o| owned_by::<ReplicaSet>(o) && o.name == release.name),
            WorkloadKind::StatefulSet
            | WorkloadKind::DaemonSet
            | WorkloadKind::Job
            | WorkloadKind::CronJob => pod
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("controller-revision-hash"))
                .is_some_and(|hash| {
                    *hash == release.name
                        || release
                            .name
                            .strip_suffix(hash.as_str())
                            .is_some_and(|rest| rest.ends_with('-'))
                }),
        })
        .filter_map(|pod| pod.metadata.name.clone())
        .collect()
}

/// The progress of the rollout of `workload`, with its `releases` (newest first), the names of
/// the current release's pods and the service's diagnoses.
pub(crate) fn progress(
    snapshot: &Snapshot,
    workload: Workload<'_>,
    releases: &[Release],
    new_pods: &[String],
    diagnoses: &[Diagnosis],
) -> (
    RolloutStatus,
    Option<StuckReason>,
    Vec<Diagnosis>,
    Vec<ObjectReference>,
) {
    let kind = workload.kind().as_str();
    let on = |path: &str| ObjectReference::field(kind, workload.name(), path.to_owned());
    let mine: Vec<Diagnosis> = diagnoses
        .iter()
        .filter(|d| d.pods.is_empty() || d.pods.iter().any(|p| new_pods.contains(p)))
        .cloned()
        .collect();
    let mut evidence = vec![on("status")];
    if let Workload::Deployment(deployment) = workload
        && deployment.spec.as_ref().and_then(|spec| spec.paused) == Some(true)
    {
        return (RolloutStatus::Paused, None, mine, vec![on("spec.paused")]);
    }
    if zeabur_graph::rolled_out(workload) {
        return (RolloutStatus::Done, None, Vec::new(), evidence);
    }
    let deadline = zeabur_graph::stalled(snapshot, workload);
    let failure = deployment_condition(workload, "ReplicaFailure").filter(|c| c.status == "True");
    let from_pods = mine.iter().find_map(|d| stuck_by(d.kind));
    let reason = from_pods
        .or_else(|| failure.map(|_| StuckReason::ReplicaFailure))
        .or_else(|| {
            deadline.then_some(match workload {
                Workload::Deployment(_) => StuckReason::DeadlineExceeded,
                Workload::StatefulSet(_)
                | Workload::DaemonSet(_)
                | Workload::Job(_)
                | Workload::CronJob(_) => StuckReason::NotReady,
            })
        });
    if failure.is_some() {
        evidence.push(on("status.conditions[type=ReplicaFailure]"));
    }
    if deadline && matches!(workload, Workload::Deployment(_)) {
        evidence.push(on("status.conditions[type=Progressing]"));
    }
    let status = match reason {
        Some(_) => RolloutStatus::Stuck,
        None if zeabur_graph::on_delete(workload)
            && releases.first().is_some_and(|r| r.pods.total == 0) =>
        {
            RolloutStatus::WaitsForDeletion
        }
        None => RolloutStatus::Progressing,
    };
    (status, reason, mine, evidence)
}

/// How far a service's rollout has come: pods of the new release and of earlier ones, ready or
/// not, and whether it is done, progressing, or stuck (with the reason and the plan that rolls
/// back). Poll it while `status` is `progressing`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/rollout", tag = "services",
    operation_id = "getServiceRollout",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset or daemonset; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = RolloutProgress), Problems<400>,
              Problems<404>))]
pub(crate) async fn rollout(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<RolloutProgress>, ApiError> {
    let Some(workload_kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    if matches!(workload_kind, WorkloadKind::Job | WorkloadKind::CronJob) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "A Job or CronJob has no rollout: each run starts new pods.",
        )));
    }
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let cluster = cluster.as_ref();
    let workload = zeabur_graph::workloads(&read.snapshot)
        .into_iter()
        .find(|w| w.kind() == workload_kind && w.name() == name)
        .ok_or_else(|| not_found(&project, workload_kind.as_str(), &name))?;
    let service = read
        .document
        .project
        .services
        .iter()
        .find(|s| s.workload.kind == workload_kind && s.workload.name == name)
        .ok_or_else(|| not_found(&project, workload_kind.as_str(), &name))?;
    let mut unreadable = read.document.errors.clone();
    let releases = history(cluster, &project, workload, &mut unreadable)
        .await?
        .of(workload, &read.snapshot.pods)?;
    let me = workload.reference();
    let current = releases.iter().find(|r| r.current);
    let new_pods = current.map_or_else(Vec::new, |r| {
        pods_of_release(workload_kind, r, &read.snapshot.pods)
    });
    let (status, reason, diagnoses, evidence) = progress(
        &read.snapshot,
        workload,
        &releases,
        &new_pods,
        &service.diagnoses,
    );
    let older = releases.iter().filter(|r| !r.current);
    let desired = zeabur_graph::replicas(workload).map_or(0, |replicas| replicas.desired);
    let rollback = current
        .and_then(|release| release.rollback_target(&releases))
        .filter(|_| matches!(status, RolloutStatus::Stuck | RolloutStatus::Progressing))
        .map(|before| PlanRequest {
            changes: vec![Change::Rollback {
                workload: me.clone(),
                revision: before.revision,
            }],
        });
    let message = match (status, reason) {
        (RolloutStatus::Stuck, Some(reason)) => {
            Message::new(&format!("rollout.stuck.{}", reason_key(reason)))
        }
        (RolloutStatus::Progressing | RolloutStatus::Stuck, _) => {
            Message::new("rollout.progressing")
        }
        (RolloutStatus::Done, _) => Message::new("rollout.done"),
        (RolloutStatus::Paused, _) => Message::new("rollout.paused"),
        (RolloutStatus::WaitsForDeletion, _) => Message::new("rollout.waitsForDeletion"),
    }
    .with("name", name.clone())
    .with("desired", desired.to_string())
    .with("updated", current.map_or(0, |r| r.pods.total).to_string());
    let mut progress = RolloutProgress {
        id: format!("{}/rollout", id::service(&project, workload_kind, &name)),
        workload: me,
        status,
        message,
        reason,
        revision: current.map(|r| r.revision),
        desired,
        updated: current.map_or(0, |r| r.pods.total),
        updated_ready: current.map_or(0, |r| r.pods.ready),
        old: older.map(|r| r.pods.total).sum(),
        diagnoses,
        news: None,
        evidence,
        rollback,
        errors: unreadable,
    };
    progress.news = news(&progress, &service.diagnoses);
    Ok(Json(progress))
}

/// What to say of `rollout` beside `wrong`, the service's diagnoses. A build that failed holds
/// back only its own image, not a release under way.
fn news(rollout: &RolloutProgress, wrong: &[Diagnosis]) -> Option<RolloutNews> {
    if rollout.status == RolloutStatus::Done || rollout.desired == 0 {
        return None;
    }
    if wrong.iter().all(|d| d.kind == DiagnosisKind::BuildFailed) {
        return Some(RolloutNews::UnderWay);
    }
    let under_way =
        rollout.revision.is_some() && (rollout.old > 0 || rollout.updated < rollout.desired);
    under_way.then_some(match (rollout.reason, rollout.workload.kind) {
        (Some(StuckReason::NotReady), _) => RolloutNews::NotReady,
        (Some(_), WorkloadKind::Deployment) => RolloutNews::Stuck,
        _ => RolloutNews::Waits,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
    use zeabur_model::StatusWord;
    use zeabur_plan::ReleasePods;

    use super::*;

    fn crash_loop() -> Diagnosis {
        typed(json!({
            "kind": "crashLoop", "severity": "fail", "container": "app", "pods": ["web-2-abcde"],
            "cause": {"key": "diagnosis.crashLoop.cause.exitCode", "params": {}},
            "why": {"key": "w", "params": {}}, "fix": {"key": "f", "params": {}},
            "evidence": [], "group": {"key": "crashLoop"},
            "fault": {"layer": "code", "fixer": "you"}, "remedy": "readLogs"}))
    }

    #[test]
    fn a_release_is_said_beside_a_problem_only_while_it_is_under_way() {
        let rollout = |kind, reason: Option<StuckReason>, patch: fn(&mut RolloutProgress)| {
            let mut rollout = RolloutProgress {
                id: String::new(),
                workload: WorkloadRef {
                    kind,
                    name: "web".to_owned(),
                },
                status: reason.map_or(RolloutStatus::Progressing, |_| RolloutStatus::Stuck),
                message: Message::new("rollout.progressing"),
                reason,
                revision: Some(5),
                desired: 1,
                updated: 1,
                updated_ready: 0,
                old: 1,
                news: None,
                diagnoses: Vec::new(),
                evidence: Vec::new(),
                rollback: None,
                errors: Vec::new(),
            };
            patch(&mut rollout);
            rollout
        };
        let as_is: fn(&mut RolloutProgress) = |_| {};
        let web = |reason, patch| rollout(WorkloadKind::Deployment, reason, patch);
        let database = |reason| rollout(WorkloadKind::StatefulSet, Some(reason), as_is);
        let wrong = |kind| {
            let mut wrong = crash_loop();
            wrong.kind = kind;
            vec![wrong]
        };
        let pull = || wrong(DiagnosisKind::ImagePull);
        for (rollout, wrong, said) in [
            (web(None, as_is), Vec::new(), Some(RolloutNews::UnderWay)),
            (
                web(None, as_is),
                wrong(DiagnosisKind::BuildFailed),
                Some(RolloutNews::UnderWay),
            ),
            (
                web(None, |r| r.status = RolloutStatus::Done),
                Vec::new(),
                None,
            ),
            (web(None, |r| r.desired = 0), Vec::new(), None),
            (web(None, as_is), pull(), Some(RolloutNews::Waits)),
            (
                web(Some(StuckReason::ImagePull), as_is),
                pull(),
                Some(RolloutNews::Stuck),
            ),
            (
                database(StuckReason::NotReady),
                pull(),
                Some(RolloutNews::NotReady),
            ),
            (
                database(StuckReason::CrashLoop),
                pull(),
                Some(RolloutNews::Waits),
            ),
            (web(None, |r| r.old = 0), pull(), None),
            (web(None, |r| r.revision = None), pull(), None),
        ] {
            assert_eq!(news(&rollout, &wrong), said, "{rollout:?}");
        }
    }

    fn typed<T: serde::de::DeserializeOwned>(object: Value) -> T {
        serde_json::from_value(object).unwrap()
    }

    /// The status light's word and the rollout panel's status, with no pod and no release.
    fn both(workload: Workload<'_>) -> (StatusWord, RolloutStatus) {
        both_in(&Snapshot::default(), workload)
    }

    /// The status light's word and the rollout panel's status in `snapshot`, with no release.
    fn both_in(snapshot: &Snapshot, workload: Workload<'_>) -> (StatusWord, RolloutStatus) {
        let summary = zeabur_graph::summarise(snapshot, workload);
        let pods = zeabur_graph::pods_of(snapshot, workload);
        let stage = zeabur_graph::stage(snapshot, workload);
        let light = zeabur_graph::status(&summary, stage, &pods, snapshot.now).word;
        (light, progress(snapshot, workload, &[], &[], &[]).0)
    }

    const UPDATING: (StatusWord, RolloutStatus) =
        (StatusWord::RollingOut, RolloutStatus::Progressing);
    const DONE: (StatusWord, RolloutStatus) = (StatusWord::Ready, RolloutStatus::Done);

    /// A StatefulSet of three replicas at observed generation 2, updated with `strategy`, and
    /// its `status`.
    fn stateful_set(strategy: &Value, status: &Value) -> StatefulSet {
        let mut status = status.clone();
        status["replicas"] = json!(3);
        status["observedGeneration"] = json!(2);
        typed(json!({"metadata": {"name": "db", "generation": 2},
            "spec": {"replicas": 3, "serviceName": "db", "selector": {}, "template": {},
                "updateStrategy": strategy},
            "status": status}))
    }

    #[test]
    fn a_stateful_set_image_change_shows_updating_until_the_update_revision_rolled_out() {
        let rolling = json!({"type": "RollingUpdate", "rollingUpdate": {"partition": 0}});
        let stage = |updated: i32, current: i32, ready: i32, current_revision: &str| {
            stateful_set(
                &rolling,
                &json!({"updatedReplicas": updated, "currentReplicas": current,
                    "readyReplicas": ready, "currentRevision": current_revision,
                    "updateRevision": "db-new"}),
            )
        };
        let cases = [
            ("old pods all ready", stage(0, 3, 3, "db-old"), UPDATING),
            ("one pod replaced", stage(1, 2, 3, "db-old"), UPDATING),
            ("a pod restarting", stage(2, 1, 2, "db-old"), UPDATING),
            ("rolled out", stage(3, 3, 3, "db-new"), DONE),
        ];
        for (name, object, expected) in &cases {
            assert_eq!(both(Workload::StatefulSet(object)), *expected, "{name}");
        }
        let mut unobserved = stage(3, 3, 3, "db-new");
        unobserved.status.as_mut().unwrap().observed_generation = Some(1);
        assert_eq!(both(Workload::StatefulSet(&unobserved)), UPDATING);
        let mut without_partition = stage(0, 3, 3, "db-old");
        without_partition.spec.as_mut().unwrap().update_strategy =
            typed(json!({"type": "RollingUpdate"}));
        assert_eq!(both(Workload::StatefulSet(&without_partition)), UPDATING);
    }

    #[test]
    fn an_on_delete_stateful_set_waits_for_deletion_and_is_done_once_every_pod_is_new() {
        let on_delete = json!({"type": "OnDelete"});
        // The controller keeps `currentRevision` for `OnDelete`, also after every pod is new.
        let object = |updated: i32, ready: i32| {
            stateful_set(
                &on_delete,
                &json!({"updatedReplicas": updated, "currentReplicas": 3 - updated,
                    "readyReplicas": ready, "currentRevision": "db-old",
                    "updateRevision": "db-new"}),
            )
        };
        let release = |pods: i32| Release {
            revision: 2,
            name: "db-new".to_owned(),
            placeholder: false,
            images: Vec::new(),
            created_at: None,
            change_cause: None,
            changed: None,
            differences: Vec::new(),
            earlier_revisions: Vec::new(),
            current: true,
            pods: ReleasePods {
                ready: pods,
                total: pods,
            },
            template: Value::Null,
            template_yaml: String::new(),
        };
        let panel = |object: &StatefulSet, pods: i32| {
            progress(
                &Snapshot::default(),
                Workload::StatefulSet(object),
                &[release(pods)],
                &[],
                &[],
            )
            .0
        };
        let waiting = object(0, 3);
        assert_eq!(panel(&waiting, 0), RolloutStatus::WaitsForDeletion);
        assert_eq!(both(Workload::StatefulSet(&waiting)).0, StatusWord::Ready);
        let recreating = object(1, 2);
        assert_eq!(panel(&recreating, 1), RolloutStatus::Progressing);
        assert_eq!(
            both(Workload::StatefulSet(&recreating)).0,
            StatusWord::RollingOut
        );
        assert_eq!(both(Workload::StatefulSet(&object(3, 3))), DONE);
    }

    #[test]
    fn a_partitioned_stateful_set_is_done_once_the_pods_above_the_partition_are_new() {
        let partition = json!({"type": "RollingUpdate", "rollingUpdate": {"partition": 2}});
        let object = |updated: i32| {
            stateful_set(
                &partition,
                &json!({"updatedReplicas": updated, "currentReplicas": 3 - updated,
                    "readyReplicas": 3, "currentRevision": "db-old",
                    "updateRevision": "db-new"}),
            )
        };
        assert_eq!(both(Workload::StatefulSet(&object(0))), UPDATING);
        assert_eq!(both(Workload::StatefulSet(&object(1))), DONE);
    }

    #[test]
    fn a_daemon_set_with_a_new_template_shows_updating_until_every_node_runs_it() {
        let object = |updated: i32| -> DaemonSet {
            typed(json!({"metadata": {"name": "agent", "generation": 2},
                "spec": {"selector": {}, "template": {}},
                "status": {"observedGeneration": 2, "desiredNumberScheduled": 3,
                    "currentNumberScheduled": 3, "updatedNumberScheduled": updated,
                    "numberAvailable": 3, "numberReady": 3, "numberMisscheduled": 0}}))
        };
        assert_eq!(both(Workload::DaemonSet(&object(0))), UPDATING);
        assert_eq!(both(Workload::DaemonSet(&object(2))), UPDATING);
        assert_eq!(both(Workload::DaemonSet(&object(3))), DONE);
    }

    #[test]
    fn a_stateful_set_or_daemon_set_with_a_pod_not_ready_for_ten_minutes_is_not_ready_in_both() {
        let now: zeabur_kube::k8s_openapi::jiff::Timestamp =
            "2026-12-08T12:00:00Z".parse().unwrap();
        let pod = |owner: &str, since: &str| -> Pod {
            typed(
                json!({"metadata": {"name": "db-0", "creationTimestamp": since,
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": owner, "name": "db",
                        "uid": "u", "controller": true}]},
                "status": {"phase": "Running", "conditions": [{"type": "Ready",
                    "status": "False", "lastTransitionTime": since}]}}),
            )
        };
        let stateful_set = |spec: Value, status: Value| -> StatefulSet {
            let mut spec_with = json!({"serviceName": "db", "selector": {}, "template": {}});
            spec_with
                .as_object_mut()
                .unwrap()
                .extend(spec.as_object().unwrap().clone());
            typed(
                json!({"metadata": {"name": "db", "uid": "u", "generation": 2}, "spec": spec_with,
                "status": status}),
            )
        };
        let daemon_set = |status: Value| -> DaemonSet {
            typed(
                json!({"metadata": {"name": "db", "uid": "u", "generation": 2},
                "spec": {"selector": {}, "template": {}}, "status": status}),
            )
        };
        let one_replica = stateful_set(
            json!({"replicas": 1}),
            json!({"replicas": 1, "observedGeneration": 2, "updatedReplicas": 1,
                "readyReplicas": 0, "currentRevision": "db-1", "updateRevision": "db-1"}),
        );
        let rolling = stateful_set(
            json!({"replicas": 3}),
            json!({"replicas": 3, "observedGeneration": 2, "updatedReplicas": 1,
                "currentReplicas": 2, "readyReplicas": 2, "currentRevision": "db-old",
                "updateRevision": "db-new"}),
        );
        let on_delete = stateful_set(
            json!({"replicas": 3, "updateStrategy": {"type": "OnDelete"}}),
            json!({"replicas": 3, "observedGeneration": 2, "updatedReplicas": 3,
                "readyReplicas": 2, "currentRevision": "db-old", "updateRevision": "db-new"}),
        );
        let partitioned = stateful_set(
            json!({"replicas": 3,
                "updateStrategy": {"type": "RollingUpdate", "rollingUpdate": {"partition": 1}}}),
            json!({"replicas": 3, "observedGeneration": 2, "updatedReplicas": 2,
                "currentReplicas": 1, "readyReplicas": 2, "currentRevision": "db-old",
                "updateRevision": "db-new"}),
        );
        let one_node = daemon_set(json!({"observedGeneration": 2, "desiredNumberScheduled": 1,
            "currentNumberScheduled": 1, "updatedNumberScheduled": 1, "numberAvailable": 0,
            "numberReady": 0, "numberMisscheduled": 0}));
        let three_nodes = daemon_set(json!({"observedGeneration": 2,
            "desiredNumberScheduled": 3, "currentNumberScheduled": 3,
            "updatedNumberScheduled": 1, "numberAvailable": 2, "numberReady": 2,
            "numberMisscheduled": 0}));
        let cases = [
            (
                Workload::StatefulSet(&one_replica),
                "StatefulSet",
                "one replica",
            ),
            (Workload::StatefulSet(&rolling), "StatefulSet", "rolling"),
            (Workload::StatefulSet(&on_delete), "StatefulSet", "OnDelete"),
            (
                Workload::StatefulSet(&partitioned),
                "StatefulSet",
                "partitioned",
            ),
            (Workload::DaemonSet(&one_node), "DaemonSet", "one node"),
            (
                Workload::DaemonSet(&three_nodes),
                "DaemonSet",
                "three nodes",
            ),
        ];
        for (workload, owner, case) in cases {
            let at = |since: &str| Snapshot {
                pods: vec![pod(owner, since)],
                now: Some(now),
                ..Snapshot::default()
            };
            let early = at("2026-12-08T11:55:00Z");
            let (word, panel) = both_in(&early, workload);
            assert_ne!(word, StatusWord::NotReady, "{case} for five minutes");
            assert_ne!(panel, RolloutStatus::Stuck, "{case} for five minutes");
            let late = at("2026-12-08T11:49:00Z");
            assert_eq!(
                both_in(&late, workload),
                (StatusWord::NotReady, RolloutStatus::Stuck),
                "{case} for eleven minutes"
            );
            let (_, reason, ..) = progress(&late, workload, &[], &[], &[]);
            assert_eq!(reason, Some(StuckReason::NotReady), "{case}");
        }
    }

    fn deployment(status: &Value) -> Deployment {
        typed(json!({"metadata": {"name": "web", "generation": 3},
            "spec": {"replicas": 2, "progressDeadlineSeconds": 600, "selector": {},
                "template": {}},
            "status": status}))
    }

    #[test]
    fn a_deployment_whose_old_replica_set_is_still_available_is_updating() {
        let surging = deployment(&json!({"observedGeneration": 3, "replicas": 3,
            "updatedReplicas": 2, "readyReplicas": 3, "availableReplicas": 3,
            "conditions": [{"type": "Available", "status": "True"},
                {"type": "Progressing", "status": "True", "reason": "ReplicaSetUpdated"}]}));
        assert_eq!(both(Workload::Deployment(&surging)), UPDATING);
        let finished = deployment(&json!({"observedGeneration": 3, "replicas": 2,
            "updatedReplicas": 2, "readyReplicas": 2, "availableReplicas": 2,
            "conditions": [{"type": "Available", "status": "True"},
                {"type": "Progressing", "status": "True", "reason": "NewReplicaSetAvailable"}]}));
        assert_eq!(both(Workload::Deployment(&finished)), DONE);
        let mut unobserved = finished;
        unobserved.metadata.generation = Some(4);
        assert_eq!(both(Workload::Deployment(&unobserved)), UPDATING);
    }

    #[test]
    fn a_crash_loop_of_a_new_pod_makes_it_stuck_and_a_deadline_says_so_without_one() {
        let object = deployment(&json!({"observedGeneration": 3, "replicas": 3,
            "updatedReplicas": 2, "readyReplicas": 2, "availableReplicas": 2,
            "conditions": [{"type": "Progressing", "status": "False",
                "reason": "ProgressDeadlineExceeded"}]}));
        let web = Workload::Deployment(&object);
        let diagnosis = crash_loop();
        let (status, reason, mine, _) = progress(
            &Snapshot::default(),
            web,
            &[],
            &["web-2-abcde".to_owned()],
            std::slice::from_ref(&diagnosis),
        );
        assert_eq!(status, RolloutStatus::Stuck);
        assert_eq!(reason, Some(StuckReason::CrashLoop));
        assert_eq!(mine, vec![diagnosis.clone()]);
        let (_, reason, mine, _) = progress(&Snapshot::default(), web, &[], &[], &[]);
        assert_eq!(reason, Some(StuckReason::DeadlineExceeded));
        assert_eq!(mine, Vec::<Diagnosis>::new());
        let (_, reason, mine, _) = progress(
            &Snapshot::default(),
            web,
            &[],
            &["web-3-zzzzz".to_owned()],
            &[diagnosis],
        );
        assert_eq!(reason, Some(StuckReason::DeadlineExceeded));
        assert_eq!(mine, Vec::<Diagnosis>::new());
    }
}
