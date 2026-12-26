//! Restoring a volume from its K8up backups:
//!
//! - `GET /projects/{p}/volumes/{claim}/restores`: the snapshots of the claim, its restores, and
//!   whether it can be restored over.
//! - `POST /projects/{p}/volumes/{claim}/restores/plan`: the changes that restore one snapshot,
//!   into a new claim or into the claim itself. Nothing is written. Only a claim that a
//!   StatefulSet's claim template made is restored into itself: its service can use no other.
//! - `GET /projects/{p}/volumes/{claim}/users`: what a restore into the claim itself waits for. The
//!   plan of one is refused while a pod mounts the claim, also a pod that is ending, or a workload
//!   can start one: it would write while the restore replaces and deletes files.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::{Controller, Stage, Workload};
use zeabur_kube::k8s_openapi::api::apps::v1::StatefulSet;
use zeabur_kube::k8s_openapi::api::core::v1::{
    LocalObjectReference, PersistentVolumeClaim, PersistentVolumeClaimSpec, Secret,
    VolumeResourceRequirements,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt, DynamicObject};
use zeabur_model::{LocalObjectRef, WorkloadRef, readiness};
use zeabur_modules::NotReadable;
use zeabur_modules::k8up::{self, JobSettings, RestoreInto, RestoreView, SnapshotView};
use zeabur_plan::{Change, Draft};

use super::backups::read_all;
use super::database_changes::unread;
use super::volume_backups::{REGION, REPOSITORY, backend, pod_config, root};
use crate::error::{ApiError, Problems, get_read, project_read, read_problem};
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
    /// The schedule of the claim's backups. Without one a restore uses `keys`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// The claim can be restored over, once nothing uses it: a StatefulSet's claim template made
    /// it, so its service cannot use a new one. Every claim can be restored into a new claim, and
    /// the others only so.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub over_claim: bool,
    /// The snapshots of the claim, newest first. Only these times can be restored, except from a
    /// repository the claim's backups no longer go to.
    pub snapshots: Vec<SnapshotView>,
    /// The Secret with the keys of `snapshots`, for a claim that has some and no schedule that
    /// names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<SnapshotKeys>,
    /// The restores of the claim's backups, newest first.
    pub restores: Vec<RestoreView>,
    /// The claim this one was restored from, while that one is still there: a service that moved
    /// to this claim can go back to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<String>,
    /// What could not be read. A K8up object that does not read leaves out only itself.
    pub errors: Vec<Status>,
}

/// The Secret that Zeabur makes for the backups of a claim. Stopping them leaves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotKeys {
    /// Its name.
    pub secret: String,
    /// It is there. Absent when that is not known: the person may not read Secrets, or the read
    /// failed and `errors` says why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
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

/// The repository that the keys in `secret` are for; `None` for a Secret of an earlier version.
fn place_of_keys(secret: &Secret) -> Option<&str> {
    std::str::from_utf8(&secret.data.as_ref()?.get(REPOSITORY)?.0).ok()
}

/// Without a schedule, a snapshot can be restored from the repository that the keys in `secret` are
/// for. That is not where the newest snapshot is when the backups moved and stopped before the
/// first one there.
fn judge_by_keys(snapshots: &mut [SnapshotView], secret: Option<&Secret>) {
    if let Some(place) = secret.and_then(place_of_keys) {
        for snapshot in snapshots {
            snapshot.elsewhere = snapshot.repository != place;
        }
    }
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
        over_claim: false,
        snapshots: Vec::new(),
        keys: None,
        restores: Vec::new(),
        restored_from: None,
        errors: unreadable,
    };
    match origin(cluster.as_ref(), &project, &claim).await {
        Ok(from) => out.restored_from = from,
        Err(error) => out.errors.push(crate::views::status_of(error)),
    }
    match cluster.list::<StatefulSet>(Some(&project)).await {
        Ok(sets) => out.over_claim = from_template(&sets, &claim),
        Err(error) => out.errors.push(crate::views::status_of(error)),
    }
    match found {
        Ok([schedules, snapshots, restores]) => {
            let (restores, mut unread) = k8up::restores(&restores, &claim).partial();
            out.restores = restores;
            let (schedules, odd) = k8up::schedules(&schedules).partial();
            unread.extend(odd);
            let schedule = k8up::schedule_of(schedules, &claim);
            let (snapshots, odd) = k8up::snapshots(&snapshots, schedule.as_ref(), &claim).partial();
            out.snapshots = snapshots;
            unread.extend(odd);
            out.schedule = schedule.and_then(|s| s.metadata.name);
            out.errors.extend(unread.iter().map(NotReadable::status));
        }
        Err(error) => out.error = Some(error),
    }
    if out.schedule.is_none() && !out.snapshots.is_empty() {
        let secret = k8up::schedule_name(&claim);
        let exists = match cluster.find::<Secret>(Some(&project), &secret).await {
            Ok(found) => {
                judge_by_keys(&mut out.snapshots, found.as_ref());
                Some(found.is_some())
            }
            Err(error) if error.is_refused() => None,
            Err(error) => {
                out.errors.push(crate::views::status_of(error));
                None
            }
        };
        out.keys = Some(SnapshotKeys { secret, exists });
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
    /// The claim itself, which a StatefulSet's claim template must have made and nothing may use
    /// ([`ClaimUsers`]). The files the snapshot does not have are deleted.
    Claim {
        /// The replicas to start the claim's service again with. The `Restore` notes them.
        replicas: Option<i32>,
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

/// What uses a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimUsers {
    /// The workloads and pods that use the claim, or that can start using it on their own.
    pub items: Vec<ClaimUser>,
    /// What could not be read: with one, `items` may miss a user.
    pub errors: Vec<Status>,
}

/// A workload that uses a claim, or a pod of no workload.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimUser {
    /// The kind of the workload, or `Pod`.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// The replicas it is set to run: 0 while its last pods end. Absent for a kind that has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i32>,
}

fn user(workload: Workload<'_>) -> ClaimUser {
    ClaimUser {
        kind: workload.kind().as_str().to_owned(),
        name: workload.name().to_owned(),
        replicas: zeabur_graph::replicas(workload).map(|r| r.desired),
    }
}

/// The users of `claim` in `snapshot`: the workloads that mount it and may write, and those of
/// the pods that mount it and have not ended.
fn users_of(snapshot: &zeabur_graph::Snapshot, claim: &str) -> Vec<ClaimUser> {
    let disk = LocalObjectRef::of::<PersistentVolumeClaim>(claim);
    let evidence = zeabur_graph::evidence(snapshot);
    let workloads = zeabur_graph::workloads(snapshot);
    let find = |reference: &WorkloadRef| workloads.iter().find(|w| w.reference() == *reference);
    let ended = |pod: &str| {
        snapshot
            .pods
            .iter()
            .filter(|p| p.metadata.name.as_deref() == Some(pod))
            .filter_map(|p| p.status.as_ref()?.phase.as_deref())
            .any(|phase| matches!(phase, "Succeeded" | "Failed"))
    };
    let mounting = evidence
        .relations_to(&disk)
        .filter_map(|relation| find(&relation.workload))
        .filter(|w| may_write(snapshot, **w))
        .map(|w| user(*w));
    let running = evidence
        .pods_using(&disk)
        .filter(|used| !ended(&used.pod))
        .map(|used| {
            let workload = match &used.controller {
                Controller::Workload(reference) => find(reference),
                Controller::NoWorkload | Controller::Absent(_) | Controller::Unresolved => None,
            };
            workload.map_or_else(
                || ClaimUser {
                    kind: "Pod".to_owned(),
                    name: used.pod.clone(),
                    replicas: None,
                },
                |w| user(*w),
            )
        });
    let all: BTreeSet<ClaimUser> = mounting.chain(running).collect();
    all.into_iter().collect()
}

/// Whether a claim template of one of `sets` made `claim`.
fn from_template(sets: &[StatefulSet], claim: &str) -> bool {
    sets.iter().any(|set| {
        let name = set.metadata.name.as_deref().unwrap_or_default();
        set.spec
            .iter()
            .flat_map(|spec| spec.volume_claim_templates.iter().flatten())
            .filter_map(|template| template.metadata.name.as_deref())
            .any(|template| zeabur_graph::created_by_claim_template(claim, template, name))
    })
}

/// The project's workloads and pods with `claim`, and what of them could not be read.
async fn around_claim(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    now: Timestamp,
) -> Result<(zeabur_graph::Snapshot, Vec<Status>), ApiError> {
    let mut objects = cluster
        .namespace_workloads(project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    // That read holds no claims, and a StatefulSet's template is matched with one by its name.
    objects.persistent_volume_claims = vec![PersistentVolumeClaim {
        metadata: ObjectMeta {
            name: Some(claim.to_owned()),
            ..ObjectMeta::default()
        },
        ..PersistentVolumeClaim::default()
    }];
    Ok(snapshot(objects, now))
}

/// What uses `claim`, read as the person. It can be restored into only when nothing does.
#[utoipa::path(get, path = "/api/v1/projects/{project}/volumes/{claim}/users", tag = "projects",
    operation_id = "getVolumeUsers",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    responses((status = 200, body = ClaimUsers), Problems<403>))]
pub(crate) async fn users(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, claim)): Path<(String, String)>,
) -> Result<Json<ClaimUsers>, ApiError> {
    let now = (state.clock)();
    let (snapshot, errors) = around_claim(cluster.as_ref(), &project, &claim, now).await?;
    Ok(Json(ClaimUsers {
        items: users_of(&snapshot, &claim),
        errors,
    }))
}

/// Refuses a restore into `claim` when no StatefulSet's claim template made it, while something
/// uses it, or when that is not known.
async fn can_restore_over(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    now: Timestamp,
) -> Result<(), ApiError> {
    let (snapshot, errors) = around_claim(cluster, project, claim, now).await?;
    if let Some(status) = errors.first() {
        return Err(ApiError::from(Problem::new(
            Kind::from_status(&status.reason, status.code),
            format!(
                "Zeabur OSS couldn't check what uses the disk {claim}: {}",
                status.message
            ),
        )));
    }
    if !from_template(&snapshot.stateful_sets, claim) {
        return Err(ApiError::from(Problem::new(
            Kind::Invalid,
            format!(
                "The disk {claim} can't be restored over, because only a disk that a StatefulSet \
                 made for itself can. Restore into a new disk, then switch the service to it."
            ),
        )));
    }
    let users = users_of(&snapshot, claim);
    if users.is_empty() {
        return Ok(());
    }
    let names: Vec<_> = users.into_iter().map(|user| user.name).collect();
    Err(ApiError::from(Problem::new(
        Kind::Conflict,
        format!(
            "The disk {claim} is still in use by {}. Stop it and wait until it has ended.",
            names.join(", ")
        ),
    )))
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

/// The Secret that the backups of `claim` had their keys in, read as the person.
async fn secret_left(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
) -> Result<Option<Secret>, ApiError> {
    let name = k8up::schedule_name(claim);
    cluster
        .find::<Secret>(Some(project), &name)
        .await
        .map_err(|e| {
            let read = get_read("", "secrets", Some(project), &name);
            read_problem(e, &format!("Secret {name}"), read)
        })
}

/// How a restore of `claim`'s backups in `repository` runs without a schedule: with the keys and
/// the region of `secret` and as the `PodConfig` that stopping the backups left, or as root
/// without one, as the backups did.
async fn without_schedule(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    repository: &str,
    secret: Option<Secret>,
) -> Result<JobSettings, ApiError> {
    let conflict = |detail| ApiError::from(Problem::new(Kind::Conflict, detail));
    let name = k8up::schedule_name(claim);
    let (endpoint, bucket) = k8up::s3_location(repository).ok_or_else(|| {
        conflict(format!(
            "The disk {claim} has no backup schedule, and its backups in {repository} aren't in S3, \
             so Zeabur OSS doesn't know their keys."
        ))
    })?;
    let secret = secret.ok_or_else(|| {
        conflict(format!(
            "The Secret {name} is gone. It had the keys and the password of the backups of the \
             disk {claim}, so they can't be restored."
        ))
    })?;
    let region = secret.data.is_some_and(|data| data.contains_key(REGION));
    let left = pod_config(cluster, project, &name).await?.is_some();
    Ok(JobSettings {
        backend: Some(backend(endpoint, bucket, &name, region)),
        pod_security_context: (!left).then(root),
        pod_config_ref: left.then_some(LocalObjectReference { name }),
    })
}

/// The changes that restore one snapshot of `claim`, read as the person. Into a new claim: the
/// claim and the `Restore`. Into the claim itself, for one that a StatefulSet's claim template
/// made: the `Restore`, once nothing uses the claim. It runs like the claim's schedule, or without
/// one with what stopping the backups left. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/volumes/{claim}/restores/plan", tag = "projects",
    operation_id = "planVolumeRestore",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    request_body = RestoreForm,
    responses((status = 200, body = Draft), Problems<404>, Problems<409>, Problems<422>))]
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
    // A snapshot that is there can be restored; one that is not may be what does not read.
    let absent = |odd: &[NotReadable], what: String| {
        odd.first()
            .map_or_else(|| missing(what), |e| unread(e.status()))
    };
    let [schedules, snapshots, _] = k8up_objects(cluster.as_ref(), &project, &mut unreadable)
        .await?
        .map_err(unread)?;
    let (schedules, mut odd) = k8up::schedules(&schedules).partial();
    let schedule = k8up::schedule_of(schedules, &claim);
    // One that does not read may be the claim's.
    if schedule.is_none()
        && let Some(e) = odd.first()
    {
        return Err(unread(e.status()));
    }
    let (mut offered, more) = k8up::snapshots(&snapshots, schedule.as_ref(), &claim).partial();
    odd.extend(more);
    let left = if schedule.is_none() {
        secret_left(cluster.as_ref(), &project, &claim).await?
    } else {
        None
    };
    judge_by_keys(&mut offered, left.as_ref());
    let snapshot = offered
        .into_iter()
        .filter(|s| s.id == form.snapshot)
        .min_by_key(|s| s.elsewhere)
        .ok_or_else(|| absent(&odd, format!("snapshot {} of claim {claim}", form.snapshot)))?;
    if snapshot.elsewhere {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "This backup is in {}. The backups of the disk {claim} don't go there now, so it \
                 can't be restored yet.",
                snapshot.repository
            ),
        )));
    }
    let read = |e| read_problem(e, &format!("project {project}"), project_read(&project));
    let source = cluster
        .find::<PersistentVolumeClaim>(Some(&project), &claim)
        .await
        .map_err(read)?
        .ok_or_else(|| missing(format!("claim {claim}")))?;
    let settings = match &schedule {
        Some(schedule) => JobSettings::of(schedule),
        None => {
            let place = &snapshot.repository;
            without_schedule(cluster.as_ref(), &project, &claim, place, left).await?
        }
    };
    let now = (state.clock)();
    let name = restore_name(&claim, now);
    let restore = |into| {
        k8up::restore(settings.clone(), &source, &name, &form.snapshot, into)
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
        RestoreTarget::Claim { replicas } => {
            can_restore_over(cluster.as_ref(), &project, &claim, now).await?;
            let replicas = replicas.filter(|r| *r > 0).unwrap_or(1);
            vec![restore(RestoreInto::Claim { replicas })?]
        }
    };
    Ok(Json(Draft::of(changes)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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
        !users_of(&snapshot, "data").is_empty()
    }

    #[test]
    fn a_pod_uses_the_claim_of_its_generic_ephemeral_volume() {
        let pod = json!({ "metadata": { "name": "job-0", "namespace": "shop" },
            "spec": { "containers": [], "volumes": [
                { "name": "scratch", "ephemeral": { "volumeClaimTemplate": { "spec": {} } } },
            ] } });
        let snapshot = zeabur_graph::Snapshot {
            pods: vec![serde_json::from_value(pod).unwrap()],
            ..zeabur_graph::Snapshot::default()
        };
        let users = |claim: &str| -> Vec<String> {
            let users = users_of(&snapshot, claim);
            users.into_iter().map(|user| user.name).collect()
        };
        assert_eq!(users("job-0-scratch"), ["job-0"]);
        assert_eq!(users("scratch"), Vec::<String>::new());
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
