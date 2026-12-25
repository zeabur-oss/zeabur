//! Restoring a volume from its K8up backups:
//!
//! - `GET /projects/{p}/volumes/{claim}/restores`: the snapshots of the claim and its restores.
//! - `POST /projects/{p}/volumes/{claim}/restores/plan`: the changes that restore one snapshot,
//!   into a new claim or into the claim itself. Nothing is written.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::{Stage, Workload};
use zeabur_kube::k8s_openapi::api::core::v1::{
    PersistentVolumeClaim, PersistentVolumeClaimSpec, VolumeResourceRequirements,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt, DynamicObject};
use zeabur_model::{WorkloadRef, readiness};
use zeabur_modules::NotReadable;
use zeabur_modules::k8up::{self, RestoreInto, RestoreView, SnapshotView};
use zeabur_plan::{Change, Draft};

use super::backups::read_all;
use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::snapshot;

/// The annotations of a claim a restore makes: the claim and the snapshot it came from.
const RESTORED_FROM: &str = "zeabur.com/restored-from";
const RESTORED_SNAPSHOT: &str = "zeabur.com/restored-snapshot";

/// The longest name of a `Restore`, so that its name fits a label value too.
const NAME_MAX: usize = 63;

/// What a claim can be restored from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeRestores {
    /// Why K8up's objects could not be read: `404 NotFound` when K8up is not installed, the
    /// refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The schedule of the claim's backups. Without one the claim cannot be restored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// The snapshots of the claim, newest first. Only these times can be restored.
    pub snapshots: Vec<SnapshotView>,
    /// The restores of the claim's backups, newest first.
    pub restores: Vec<RestoreView>,
    /// The claim this one was restored from, while that one is still there: a service that moved
    /// to this claim can go back to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<String>,
    /// What could not be read. A K8up object that does not read leaves out only itself.
    pub errors: Vec<Status>,
}

#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
async fn k8up_objects(
    cluster: &dyn Cluster,
    project: &str,
    unreadable: &mut Vec<Status>,
) -> Result<Result<[Vec<DynamicObject>; 3], Status>, ApiError> {
    read_all(
        cluster,
        [&k8up::SCHEDULES, &k8up::SNAPSHOTS, &k8up::RESTORES],
        Some(project),
        unreadable,
    )
    .await
    .map_err(|e| ApiError::from(e.into_problem(&format!("volume restores of {project}"))))
}

/// The claim that a restore made `claim` from, when it is still there.
async fn origin(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
) -> Result<Option<String>, zeabur_kube::ClusterError> {
    let find = |name: String| async move {
        cluster
            .find::<PersistentVolumeClaim>(Some(project), &name)
            .await
    };
    let Some(from) = find(claim.to_owned())
        .await?
        .and_then(|c| c.metadata.annotations?.remove(RESTORED_FROM))
    else {
        return Ok(None);
    };
    Ok(find(from).await?.and_then(|c| c.metadata.name))
}

/// What `claim` can be restored from: the snapshots K8up lists for it and its restores, read as
/// the person.
#[utoipa::path(get, path = "/api/v1/projects/{project}/volumes/{claim}/restores", tag = "projects",
    operation_id = "getVolumeRestores",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    responses((status = 200, body = VolumeRestores), Problems<403>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path((project, claim)): Path<(String, String)>,
) -> Result<Json<VolumeRestores>, ApiError> {
    let mut unreadable = Vec::new();
    let found = k8up_objects(cluster.as_ref(), &project, &mut unreadable).await?;
    let mut out = VolumeRestores {
        error: None,
        schedule: None,
        snapshots: Vec::new(),
        restores: Vec::new(),
        restored_from: None,
        errors: unreadable,
    };
    match origin(cluster.as_ref(), &project, &claim).await {
        Ok(from) => out.restored_from = from,
        Err(error) => out.errors.push(crate::views::status_of(error)),
    }
    match found {
        Ok([schedules, snapshots, restores]) => {
            let mut unread = Vec::new();
            out.restores = k8up::restores(&restores, &claim, &mut unread);
            if let Some(schedule) = k8up::schedule_of(&schedules, &claim, &mut unread) {
                out.schedule.clone_from(&schedule.metadata.name);
                out.snapshots = k8up::snapshots(&snapshots, &schedule, &claim, &mut unread);
            }
            out.errors.extend(unread.iter().map(NotReadable::status));
        }
        Err(error) => out.error = Some(error),
    }
    Ok(Json(out))
}

/// A restore of one snapshot of a claim.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestoreForm {
    /// restic's ID of the snapshot: one of the claim's.
    pub snapshot: String,
    /// Where the files go.
    pub into: RestoreTarget,
}

/// Where a restore writes the files.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RestoreTarget {
    /// A new claim like the claim, of this name. The claim stays as it is.
    NewClaim {
        /// The new claim's name.
        name: String,
    },
    /// The claim itself. `workload` mounts it: it stops while the restore runs, and the files
    /// the snapshot does not have are deleted.
    Claim {
        /// The workload that mounts the claim.
        workload: WorkloadRef,
    },
}

fn internal(what: &str, error: &serde_json::Error) -> ApiError {
    ApiError::from(Problem::new(
        Kind::Internal,
        format!("Zeabur could not write the {what}: {error}"),
    ))
}

/// `<claim>-restore-<UTC time to the second>`, with the claim cut so the name fits.
fn restore_name(claim: &str, now: Timestamp) -> String {
    let stamp = format!("-restore-{}", now.strftime("%Y%m%d-%H%M%S"));
    let keep = NAME_MAX.saturating_sub(stamp.len()).min(claim.len());
    let cut = claim.get(..keep).unwrap_or(claim).trim_end_matches('-');
    format!("{cut}{stamp}")
}

/// A new claim named `name` like `claim`: its access modes, storage class, volume mode and size,
/// annotated with what it is restored from.
fn new_claim(claim: &PersistentVolumeClaim, name: &str, snapshot: &str) -> PersistentVolumeClaim {
    let spec = claim.spec.clone().unwrap_or_default();
    let size = spec
        .resources
        .and_then(|r| r.requests)
        .and_then(|r| r.get("storage").cloned())
        .unwrap_or_else(|| Quantity("1Gi".to_owned()));
    PersistentVolumeClaim {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            annotations: Some(BTreeMap::from([
                (
                    RESTORED_FROM.to_owned(),
                    claim.metadata.name.clone().unwrap_or_default(),
                ),
                (RESTORED_SNAPSHOT.to_owned(), snapshot.to_owned()),
            ])),
            ..ObjectMeta::default()
        },
        spec: Some(PersistentVolumeClaimSpec {
            access_modes: spec
                .access_modes
                .filter(|m| !m.is_empty())
                .or_else(|| Some(vec!["ReadWriteOnce".to_owned()])),
            storage_class_name: spec.storage_class_name,
            volume_mode: spec.volume_mode,
            resources: Some(VolumeResourceRequirements {
                requests: Some(BTreeMap::from([("storage".to_owned(), size)])),
                ..VolumeResourceRequirements::default()
            }),
            ..PersistentVolumeClaimSpec::default()
        }),
        status: None,
    }
}

/// A workload other than `workload` that runs and mounts `claim`: it would go on writing to it
/// while a restore clears it.
fn other_user(
    snapshot: &zeabur_graph::Snapshot,
    claim: &str,
    workload: &WorkloadRef,
) -> Option<String> {
    zeabur_graph::workloads(snapshot)
        .into_iter()
        .filter(|w| w.kind() != workload.kind || w.name() != workload.name)
        .filter(|w| may_write(snapshot, *w))
        .find(|w| {
            w.pod_spec()
                .and_then(|spec| spec.volumes.as_ref())
                .into_iter()
                .flatten()
                .filter_map(|v| v.persistent_volume_claim.as_ref())
                .any(|source| source.claim_name == claim)
        })
        .map(|w| w.name().to_owned())
}

/// Whether a pod of `workload` runs or can start on its own. A Job that finished, and a suspended
/// Job or CronJob with no run left, have none.
fn may_write(snapshot: &zeabur_graph::Snapshot, workload: Workload<'_>) -> bool {
    let stage = zeabur_graph::stage(snapshot, workload);
    match workload {
        Workload::Job(_) => {
            !matches!(stage, Stage::Completed | Stage::Suspended)
                && zeabur_graph::readiness(workload).status != readiness::Status::Failed
        }
        Workload::CronJob(cron_job) => {
            let runs = cron_job
                .status
                .as_ref()
                .and_then(|status| status.active.as_ref())
                .is_some_and(|active| !active.is_empty());
            runs || !matches!(stage, Stage::Suspended)
        }
        Workload::Deployment(_) | Workload::StatefulSet(_) | Workload::DaemonSet(_) => {
            zeabur_graph::replicas(workload).is_none_or(|r| r.desired > 0)
        }
    }
}

/// The changes that restore one snapshot of `claim`, read as the person. Into a new claim: the
/// claim and the `Restore`. Into the claim itself: the workload scaled to zero, and the `Restore`,
/// which notes the replicas to start it again with. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/volumes/{claim}/restores/plan", tag = "projects",
    operation_id = "planVolumeRestore",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    request_body = RestoreForm,
    responses((status = 200, body = Draft), Problems<404>, Problems<409>))]
pub(crate) async fn draft(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, claim)): Path<(String, String)>,
    Json(form): Json<RestoreForm>,
) -> Result<Json<Draft>, ApiError> {
    let missing = |what: String| {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Project {project} has no {what}, or you cannot see it."),
        ))
    };
    let mut unreadable = Vec::new();
    let no_schedule = || missing(format!("backup schedule of claim {claim}"));
    let [schedules, snapshots, _] = k8up_objects(cluster.as_ref(), &project, &mut unreadable)
        .await?
        .map_err(|status| {
            ApiError::from(Problem::new(
                Kind::from_status(&status.reason, status.code),
                status.message,
            ))
        })?;
    let mut unread = Vec::new();
    let schedule = k8up::schedule_of(&schedules, &claim, &mut unread).ok_or_else(no_schedule)?;
    if !k8up::snapshots(&snapshots, &schedule, &claim, &mut unread)
        .iter()
        .any(|s| s.id == form.snapshot)
    {
        return Err(missing(format!(
            "snapshot {} of claim {claim}",
            form.snapshot
        )));
    }
    let read = |e| read_problem(e, &format!("project {project}"), project_read(&project));
    let source = cluster
        .find::<PersistentVolumeClaim>(Some(&project), &claim)
        .await
        .map_err(read)?
        .ok_or_else(|| missing(format!("claim {claim}")))?;
    let now = (state.clock)();
    let name = restore_name(&claim, now);
    let restore = |into| {
        k8up::restore(&schedule, &source, &name, &form.snapshot, into)
            .map(|object| Change::Create {
                object,
                yaml: None,
                generate: BTreeMap::new(),
                copy_from: None,
            })
            .map_err(|e| internal("K8up restore", &e))
    };
    let changes = match &form.into {
        RestoreTarget::NewClaim { name: into } => {
            let object = serde_json::to_value(new_claim(&source, into, &form.snapshot))
                .map_err(|e| internal("claim", &e))?;
            vec![
                Change::Create {
                    object,
                    yaml: None,
                    generate: BTreeMap::new(),
                    copy_from: None,
                },
                restore(RestoreInto::NewClaim(into))?,
            ]
        }
        RestoreTarget::Claim { workload } => {
            let objects = cluster.namespace_workloads(&project).await.map_err(read)?;
            let (snapshot, _) = snapshot(objects, now);
            let found = zeabur_graph::workloads(&snapshot)
                .into_iter()
                .find(|w| w.kind() == workload.kind && w.name() == workload.name)
                .ok_or_else(|| missing(format!("{:?} named {}", workload.kind, workload.name)))?;
            if let Some(other) = other_user(&snapshot, &claim, workload) {
                return Err(ApiError::from(Problem::new(
                    Kind::Conflict,
                    format!(
                        "{other} uses the disk {claim} too and is not stopped. Restore into a new \
                         disk, or stop {other} first."
                    ),
                )));
            }
            let replicas = zeabur_graph::replicas(found)
                .map(|r| r.desired)
                .filter(|r| *r > 0)
                .unwrap_or(1);
            vec![
                Change::Scale {
                    workload: workload.clone(),
                    replicas: 0,
                },
                restore(RestoreInto::Claim { replicas })?,
            ]
        }
    };
    Ok(Json(Draft::of(changes)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_model::WorkloadKind;

    use super::*;

    #[test]
    fn a_restore_name_fits_a_label_value() {
        let now: Timestamp = "2026-12-08T09:05:03Z".parse().unwrap();
        assert_eq!(restore_name("data", now), "data-restore-20261208-090503");
        let long = format!("{}-x", "a".repeat(60));
        let name = restore_name(&long, now);
        assert_eq!(name.len(), NAME_MAX);
        assert!(name.ends_with("a-restore-20261208-090503"), "{name}");
    }

    /// Whether the restore of `data` is refused because of `object`, which mounts it.
    fn blocks(kind: &str, mut object: serde_json::Value) -> bool {
        object["metadata"] = json!({ "name": "other", "namespace": "shop" });
        let pod = json!({ "spec": { "containers": [], "volumes": [
            { "name": "data", "persistentVolumeClaim": { "claimName": "data" } },
        ] } });
        let template = match kind {
            "CronJob" => "/spec/jobTemplate/spec",
            _ => "/spec",
        };
        object.pointer_mut(template).unwrap()["template"] = pod;
        let mut snapshot = zeabur_graph::Snapshot::default();
        match kind {
            "CronJob" => snapshot.cron_jobs = vec![serde_json::from_value(object).unwrap()],
            _ => snapshot.jobs = vec![serde_json::from_value(object).unwrap()],
        }
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        other_user(&snapshot, "data", &web).is_some()
    }

    #[test]
    fn only_a_job_that_runs_or_can_run_blocks_a_restore() {
        let ended = |kind: &str| json!({ "conditions": [{ "type": kind, "status": "True" }] });
        for (kind, object, expected) in [
            (
                "Job",
                json!({ "spec": {}, "status": { "active": 1 } }),
                true,
            ),
            // Its next try has not started.
            (
                "Job",
                json!({ "spec": {}, "status": { "failed": 1 } }),
                true,
            ),
            (
                "Job",
                json!({ "spec": {}, "status": ended("Complete") }),
                false,
            ),
            (
                "Job",
                json!({ "spec": {}, "status": ended("Failed") }),
                false,
            ),
            ("Job", json!({ "spec": { "suspend": true } }), false),
            (
                "CronJob",
                json!({ "spec": { "schedule": "@daily", "jobTemplate": { "spec": {} } } }),
                true,
            ),
            (
                "CronJob",
                json!({ "spec": { "schedule": "@daily", "suspend": true, "jobTemplate": { "spec": {} } } }),
                false,
            ),
            (
                "CronJob",
                json!({ "spec": { "schedule": "@daily", "suspend": true, "jobTemplate": { "spec": {} } },
                "status": { "active": [{ "name": "run" }] } }),
                true,
            ),
        ] {
            assert_eq!(blocks(kind, object.clone()), expected, "{kind} {object}");
        }
    }
}
