//! Restoring a volume from its K8up backups:
//!
//! - `GET /projects/{p}/volumes/{claim}/restores`: the snapshots of the claim, its restores, and
//!   whether it can be restored over.
//! - `GET /projects/{p}/volume-restores`: the same for several disks of one project.
//! - `POST /projects/{p}/volumes/{claim}/restores/plan`: the changes that restore one snapshot,
//!   into a new claim or into the claim itself. Nothing is written. Only a claim that a
//!   StatefulSet's claim template made is restored into itself: its service can use no other.
//! - `GET /projects/{p}/volumes/{claim}/users`: what a restore into the claim itself waits for. The
//!   plan of one is refused while a pod mounts the claim, also a pod that is ending, or a workload
//!   can start one: it would write while the restore replaces and deletes files.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{RawQuery, State};
use futures_util::TryFutureExt as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::{Controller, OwnerGraph, Stage, Workload};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::apps::v1::StatefulSet;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::{
    LocalObjectReference, PersistentVolumeClaim, PersistentVolumeClaimSpec, Pod, Secret,
    VolumeResourceRequirements,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt, DynamicObject, LogOptions, unavailable_log};
use zeabur_model::kernel::names::REPLICAS;
use zeabur_model::{LocalObjectRef, WorkloadRef, readiness};
use zeabur_modules::backups::Outcome;
use zeabur_modules::k8up::crd::Restore;
use zeabur_modules::k8up::{
    self, JobSettings, REPOSITORY_ANNOTATION, RestoreInto, RestoreView, SnapshotView,
};
use zeabur_modules::{NotReadable, Reading};
use zeabur_plan::{Change, Draft, Write};

use super::backups::read_all;
use super::database_changes::unread;
use super::volume_backups::{REGION, backend, pod_config, root};
use crate::error::{ApiError, Problems, get_read, list_of, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::snapshot;

/// How many claims to read at a time, and how many logs to read per request.
const CONCURRENCY: usize = 8;

/// The annotations of a claim a restore makes: the claim and the snapshot it came from.
const RESTORED_FROM: &str = "zeabur.com/restored-from";
const RESTORED_FROM_UID: &str = "zeabur.com/restored-from-uid";
const RESTORED_SNAPSHOT: &str = "zeabur.com/restored-snapshot";

/// The longest name of a `Restore`, so that its name fits a label value too.
const NAME_MAX: usize = 63;

/// What a claim can be restored from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeRestores {
    /// Why restore points could not be determined. The schedule and restore history
    /// are still shown when available. A missing K8up API gives 404.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The schedule of the claim's backups. Without one a restore uses `keys`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// For a StatefulSet's own disk, whether the set is scaled to zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub over_claim: Option<bool>,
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

fn annotation<'a>(
    object: Option<&'a impl zeabur_kube::k8s_openapi::Metadata<Ty = ObjectMeta>>,
    key: &str,
) -> Option<&'a str> {
    let annotations = object?.metadata().annotations.as_ref()?;
    annotations.get(key).map(String::as_str)
}

/// The claim that a restore made `claim` from, when it is still there.
async fn origin(
    cluster: &dyn Cluster,
    project: &str,
    claim: Option<&PersistentVolumeClaim>,
) -> Result<Option<String>, zeabur_kube::ClusterError> {
    let Some((from, uid)) =
        annotation(claim, RESTORED_FROM).zip(annotation(claim, RESTORED_FROM_UID))
    else {
        return Ok(None);
    };
    let found = cluster
        .find::<PersistentVolumeClaim>(Some(project), from)
        .await?;
    Ok(found
        .filter(|c| c.metadata.uid.as_deref() == Some(uid))
        .and_then(|c| c.metadata.name))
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
    let lists = lists(cluster.as_ref(), &project).await;
    let mut read = of_claim(cluster.as_ref(), &project, &claim, &lists).await;
    read_logs(cluster.as_ref(), &project, read.restores.iter_mut()).await;
    Ok(Json(read))
}

/// What each disk can be restored from.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectVolumeRestores {
    /// One answer per requested claim.
    pub items: Vec<ClaimRestores>,
}

/// A claim and its restore options.
#[derive(Debug, Serialize, ToSchema)]
pub struct ClaimRestores {
    /// The claim's name.
    pub claim: String,
    /// Its backups and restores.
    pub read: VolumeRestores,
}

/// The restore options for the disks shown on the project's backups page.
#[utoipa::path(get, path = "/api/v1/projects/{project}/volume-restores", tag = "projects",
    operation_id = "listVolumeRestores",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claims" = String, Query, description = "Claim names separated by commas")),
    responses((status = 200, body = ProjectVolumeRestores), Problems<400>, Problems<403>))]
pub(crate) async fn list(
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ProjectVolumeRestores>, ApiError> {
    let names = form_urlencoded::parse(raw.as_deref().unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "claims")
        .map_or_else(Default::default, |(_, names)| names);
    let claims: BTreeSet<_> = names.split(',').collect();
    if claims
        .iter()
        .any(|name| !zeabur_core::dns::is_dns_subdomain(name))
    {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "Give the disk names separated by commas.",
        )));
    }
    let cluster = cluster.as_ref();
    let lists = lists(cluster, &project).await;
    let mut items = Vec::new();
    for part in claims.into_iter().collect::<Vec<_>>().chunks(CONCURRENCY) {
        let reads = part
            .iter()
            .map(|claim| of_claim(cluster, &project, claim, &lists));
        let answers = futures_util::future::join_all(reads).await;
        items.extend(part.iter().zip(answers).map(|(claim, read)| ClaimRestores {
            claim: (*claim).to_owned(),
            read,
        }));
    }
    read_logs(
        cluster,
        &project,
        items.iter_mut().flat_map(|item| &mut item.read.restores),
    )
    .await;
    Ok(Json(ProjectVolumeRestores { items }))
}

fn owned_by(meta: &ObjectMeta, version: &str, kind: &str, name: &str, uid: &str) -> bool {
    meta.owner_references
        .iter()
        .flatten()
        .any(|r| r.api_version == version && r.kind == kind && r.name == name && r.uid == uid)
}

fn finished_pod<'a>(restore: &RestoreView, jobs: &[Job], pods: &'a [Pod]) -> Option<&'a str> {
    let name = format!("restore-{}", restore.name);
    let uid = restore.log_uid.as_deref()?;
    let job = jobs.iter().find(|j| {
        j.metadata.name.as_ref() == Some(&name)
            && owned_by(&j.metadata, "k8up.io/v1", "Restore", &restore.name, uid)
    })?;
    let job_uid = job.metadata.uid.as_deref()?;
    pods.iter()
        .filter(|pod| {
            let meta = &pod.metadata;
            matches!(
                pod.status.as_ref().and_then(|s| s.phase.as_deref()),
                Some("Succeeded" | "Failed")
            ) && meta.labels.as_ref().is_some_and(|labels| {
                labels
                    .get("batch.kubernetes.io/job-name")
                    .or_else(|| labels.get("job-name"))
                    == Some(&name)
            }) && owned_by(meta, "batch/v1", "Job", &name, job_uid)
        })
        .max_by_key(|pod| pod.metadata.creation_timestamp.as_ref().map(|t| t.0))
        .and_then(|pod| pod.metadata.name.as_deref())
}

async fn read_logs<'a>(
    cluster: &dyn Cluster,
    project: &str,
    restores: impl Iterator<Item = &'a mut RestoreView>,
) {
    let mut completed: Vec<_> = restores.filter(|r| r.log_uid.is_some()).collect();
    if completed.is_empty() {
        return;
    }
    completed.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    for r in completed.iter_mut().skip(CONCURRENCY) {
        r.log_error = Some(Status::new(
            429,
            "LogLimit",
            "Only the newest restores have logs in this view.",
        ));
    }
    completed.truncate(CONCURRENCY);
    let (jobs, pods) = match tokio::try_join!(
        cluster
            .list::<Job>(Some(project))
            .map_err(|e| crate::views::unread(list_of::<Job>(Some(project)), e)),
        cluster
            .list::<Pod>(Some(project))
            .map_err(|e| crate::views::unread(list_of::<Pod>(Some(project)), e))
    ) {
        Ok(lists) => lists,
        Err(status) => {
            for r in completed {
                r.log_error = Some(status.clone());
            }
            return;
        }
    };
    futures_util::future::join_all(completed.into_iter().map(|r| {
        let pod = finished_pod(r, &jobs, &pods);
        async move {
            match restore_log(cluster, project, pod).await {
                Ok(result) => (r.outcome, r.message) = result,
                Err(error) => r.log_error = Some(error),
            }
        }
    }))
    .await;
}

async fn restore_log(
    cluster: &dyn Cluster,
    project: &str,
    pod: Option<&str>,
) -> Result<(Outcome, Option<String>), Status> {
    const LIMIT: u32 = 64 * 1024;
    let gone = || Status::new(404, "NotFound", "The restore log is gone.");
    let options = LogOptions {
        tail_lines: Some(200),
        limit_bytes: Some(i64::from(LIMIT)),
        ..LogOptions::default()
    };
    let pod = pod.ok_or_else(gone)?;
    let log = cluster
        .pod_logs(project, pod, &options)
        .await
        .map_err(|e| crate::views::unread(get_read("", "pods/log", Some(project), pod), e));
    match log {
        Err(e) if e.code == 400 && unavailable_log(&e.message).is_some() => Err(gone()),
        Ok(text) if unavailable_log(&text).is_some() => Err(gone()),
        Ok(text) => {
            let result = k8up::restore_result(&text);
            // The byte limit can cut off a fatal error after the summary.
            if text.len() >= LIMIT as usize && result.0 != Outcome::Failed {
                return Err(Status::new(
                    413,
                    "LogLimitBytes",
                    "The restore log was cut short.",
                ));
            }
            Ok(result)
        }
        Err(error) => Err(error),
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "K8up reads schedules, snapshots and restores through the generic list path"
)]
struct Lists {
    schedules: Vec<DynamicObject>,
    snapshots: Vec<DynamicObject>,
    restores: Vec<DynamicObject>,
    error: Option<Status>,
    sets: Vec<StatefulSet>,
    errors: Vec<Status>,
}

async fn lists(cluster: &dyn Cluster, project: &str) -> Lists {
    let mut errors = Vec::new();
    let read =
        async |kind| match crate::cluster::modules::read_in(cluster, kind, Some(project)).await {
            Ok(Reading::Objects(objects)) => Ok(objects),
            Ok(Reading::NotInstalled(status) | Reading::Refused(status)) => Err(status),
            Err(error) => Err(crate::views::status_of(error)),
        };
    let schedules = read(&k8up::SCHEDULES).await;
    let snapshots = read(&k8up::SNAPSHOTS).await;
    let error = schedules
        .as_ref()
        .err()
        .or_else(|| snapshots.as_ref().err())
        .cloned();
    if let (Err(_), Err(other)) = (&schedules, &snapshots)
        && !other.is_not_found()
    {
        errors.push(other.clone());
    }
    let restores = read(&k8up::RESTORES).await.unwrap_or_else(|status| {
        if !status.is_not_found() || !error.as_ref().is_some_and(Status::is_not_found) {
            errors.push(status);
        }
        Vec::new()
    });
    let sets = match cluster.list::<StatefulSet>(Some(project)).await {
        Ok(sets) => sets,
        Err(error) => {
            errors.push(crate::views::status_of(error));
            Vec::new()
        }
    };
    Lists {
        schedules: schedules.unwrap_or_default(),
        snapshots: snapshots.unwrap_or_default(),
        restores,
        error,
        sets,
        errors,
    }
}

async fn of_claim(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    lists: &Lists,
) -> VolumeRestores {
    let mut out = VolumeRestores {
        error: lists.error.clone(),
        schedule: None,
        over_claim: template_owner(&lists.sets, claim).map(stopped),
        snapshots: Vec::new(),
        keys: None,
        restores: Vec::new(),
        restored_from: None,
        errors: lists.errors.clone(),
    };
    let own = match cluster
        .find::<PersistentVolumeClaim>(Some(project), claim)
        .await
    {
        Ok(own) => own,
        Err(error) => {
            out.errors.push(crate::views::status_of(error));
            None
        }
    };
    match origin(cluster, project, own.as_ref()).await {
        Ok(from) => out.restored_from = from,
        Err(error) => out.errors.push(crate::views::status_of(error)),
    }
    {
        let Lists {
            schedules,
            snapshots,
            restores,
            ..
        } = lists;
        let (restores, mut unread) = k8up::restores(restores, claim).partial();
        out.restores = restores;
        let (schedules, odd) = k8up::schedules(schedules).partial();
        let schedule = k8up::schedule_of(schedules, claim);
        if schedule.is_none()
            && let Some(reason) = odd.first()
        {
            out.error = Some(reason.status());
        }
        unread.extend(odd);
        let noted = annotation(own.as_ref(), REPOSITORY_ANNOTATION);
        let (snapshots, odd) =
            k8up::snapshots(snapshots, schedule.as_ref(), noted, claim).partial();
        out.snapshots = snapshots;
        unread.extend(odd);
        out.schedule = schedule.and_then(|s| s.metadata.name);
        out.errors.extend(unread.iter().map(NotReadable::status));
    }
    if out.error.is_none() && out.schedule.is_none() && !out.snapshots.is_empty() {
        let secret = k8up::schedule_name(claim);
        let exists = match cluster.find::<Secret>(Some(project), &secret).await {
            Ok(found) => Some(found.is_some()),
            Err(error) if error.is_refused() => None,
            Err(error) => {
                out.errors.push(crate::views::status_of(error));
                None
            }
        };
        out.keys = Some(SnapshotKeys { secret, exists });
    }
    out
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
    Claim,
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
                (
                    RESTORED_FROM_UID.to_owned(),
                    claim.metadata.uid.clone().unwrap_or_default(),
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

fn stopped(set: &StatefulSet) -> bool {
    set.spec.as_ref().and_then(|spec| spec.replicas) == Some(0)
}

fn template_owner<'a>(sets: &'a [StatefulSet], claim: &str) -> Option<&'a StatefulSet> {
    sets.iter().find(|set| {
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
    disk: &ObjectMeta,
    now: Timestamp,
) -> Result<BTreeMap<String, String>, ApiError> {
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
    let Some(set) = template_owner(&snapshot.stateful_sets, claim) else {
        return Err(ApiError::from(Problem::new(
            Kind::Invalid,
            format!(
                "The disk {claim} can't be restored over, because only a disk that a StatefulSet \
                 made for itself can. Restore into a new disk, then switch the service to it."
            ),
        )));
    };
    let users = users_of(&snapshot, claim);
    if !users.is_empty() {
        let names: Vec<_> = users.into_iter().map(|user| user.name).collect();
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "The disk {claim} is still in use by {}. Stop it and wait until it has ended.",
                names.join(", ")
            ),
        )));
    }
    let unverified = || review_again(claim, "The disk or service could not be verified.");
    if !stopped(set) || disk.uid.as_deref().is_none_or(str::is_empty) {
        return Err(unverified());
    }
    [
        ("zeabur.com/claim-version", &disk.resource_version),
        ("zeabur.com/statefulset-uid", &set.metadata.uid),
        (
            "zeabur.com/statefulset-version",
            &set.metadata.resource_version,
        ),
    ]
    .into_iter()
    .map(|(key, value)| {
        let value = value
            .as_ref()
            .filter(|v| !v.is_empty())
            .ok_or_else(unverified)?;
        Ok((key.to_owned(), value.clone()))
    })
    .chain(annotation(Some(set), REPLICAS).map(|n| Ok((REPLICAS.to_owned(), n.to_owned()))))
    .collect()
}

fn review_again(claim: &str, reason: &str) -> ApiError {
    crate::pods::files::refuse(
        Kind::Conflict,
        &format!(
            "{reason} Review disk {claim}, what uses it and its StatefulSet again before restoring."
        ),
        "reviewRestore",
        &[("claim", claim)],
    )
}

/// A create checks only the new Restore. Check its disk before the first write of the plan.
pub(super) async fn check_restores(
    cluster: &dyn Cluster,
    project: &str,
    writes: &[super::writes::ReviewedWrite],
    now: Timestamp,
) -> Result<(), ApiError> {
    for write in writes {
        if write.target.kind != k8up::RESTORES.kind
            || write.target.api_version != k8up::RESTORES.resource().api_version()
        {
            continue;
        }
        let Write::Create { body } = &write.write else {
            continue;
        };
        let restore: Restore = zeabur_plan::json::read(body)?;
        let Some(folder) = restore.spec.restore_method.and_then(|m| m.folder) else {
            continue;
        };
        let claim = folder.claim_name;
        let owner = OwnerGraph::references(&restore.metadata)
            .iter()
            .find(|o| o.kind == PersistentVolumeClaim::KIND && o.name == claim);
        if owner.is_none() && restore.spec.delete != Some(true) {
            continue;
        }
        let again = || review_again(&claim, "The disk or service no longer matches the plan.");
        let disk = cluster
            .find::<PersistentVolumeClaim>(Some(project), &claim)
            .await
            .map_err(|error| review_again(&claim, &error.to_string()))?
            .ok_or_else(again)?;
        let versions = can_restore_over(cluster, project, &claim, &disk.metadata, now)
            .await
            .map_err(|error| review_again(&claim, &error.0.detail))?;
        let reviewed = restore.metadata.annotations.as_ref().ok_or_else(again)?;
        if owner.map(|o| &o.uid) != disk.metadata.uid.as_ref()
            || versions
                .iter()
                .any(|(key, version)| reviewed.get(key) != Some(version))
        {
            return Err(again());
        }
    }
    Ok(())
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

/// How a restore of `claim`'s backups in `repository` runs without a schedule: with the keys and
/// the region of the Secret and as the `PodConfig` that stopping the backups left, or as root
/// without one, as the backups did.
async fn without_schedule(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    repository: &str,
) -> Result<JobSettings, ApiError> {
    let conflict = |detail| ApiError::from(Problem::new(Kind::Conflict, detail));
    let name = k8up::schedule_name(claim);
    let (endpoint, bucket) = k8up::s3_location(repository).ok_or_else(|| {
        conflict(format!(
            "The disk {claim} has no backup schedule, and its backups in {repository} aren't in S3, \
             so Zeabur OSS doesn't know their keys."
        ))
    })?;
    let secret = cluster
        .find::<Secret>(Some(project), &name)
        .await
        .map_err(|e| {
            let read = get_read("", "secrets", Some(project), &name);
            read_problem(e, &format!("Secret {name}"), read)
        })?
        .ok_or_else(|| {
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
    let [schedules, snapshots] = read_all(
        cluster.as_ref(),
        [&k8up::SCHEDULES, &k8up::SNAPSHOTS],
        Some(&project),
        &mut unreadable,
    )
    .await
    .map_err(|e| ApiError::from(e.into_problem(&format!("volume restores of {project}"))))?
    .map_err(unread)?;
    let (schedules, mut odd) = k8up::schedules(&schedules).partial();
    let schedule = k8up::schedule_of(schedules, &claim);
    // One that does not read may be the claim's.
    if schedule.is_none()
        && let Some(e) = odd.first()
    {
        return Err(unread(e.status()));
    }
    let read = |e| read_problem(e, &format!("project {project}"), project_read(&project));
    let source = cluster
        .find::<PersistentVolumeClaim>(Some(&project), &claim)
        .await
        .map_err(read)?
        .ok_or_else(|| missing(format!("claim {claim}")))?;
    let noted = annotation(Some(&source), REPOSITORY_ANNOTATION);
    let (offered, more) = k8up::snapshots(&snapshots, schedule.as_ref(), noted, &claim).partial();
    odd.extend(more);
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
    let settings = match &schedule {
        Some(schedule) => JobSettings::of(schedule),
        None => without_schedule(cluster.as_ref(), &project, &claim, &snapshot.repository).await?,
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
        RestoreTarget::Claim => {
            let annotations =
                can_restore_over(cluster.as_ref(), &project, &claim, &source.metadata, now).await?;
            vec![restore(RestoreInto::Claim { annotations })?]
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
