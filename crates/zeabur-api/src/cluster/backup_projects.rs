//! What the cluster's backups hold of each project.
//!
//! - `GET /api/v1/cluster/backups/projects`: every project, with how far back Velero can restore
//!   it, how the backups of its data stand, and what fails or cannot be read. Each state is the one
//!   `GET /api/v1/projects/{project}/backups` gives, so the cluster page and the project page say
//!   the same.
//! - `GET /api/v1/cluster/backups/deleted-projects`: the projects only the backups still hold. A
//!   backup of the whole cluster names no namespaces, so Zeabur downloads Velero's list of its
//!   objects, for the newest `SEARCHED` backups. Only the archive holds the namespaces' labels, so
//!   Zeabur downloads it only for the newest backup that lists a namespace that is gone.
//! - `GET /api/v1/cluster/backups/{backup}/projects`: the projects one backup can bring back. The
//!   two lists above stop at a number of backups, and a person can restore any of them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use futures_util::StreamExt as _;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_PROJECT, is_system_namespace};
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::backups::{Coverage, CoverageState, Outcome, Target, TargetKind};
use zeabur_modules::velero;
use zeabur_modules::velero::cluster::BackupView;
use zeabur_modules::velero::holds::Holds;

use crate::cluster::backup_download;
use crate::cluster::backups::{VeleroBackups, backup_history, velero_backups, velero_namespace};
use crate::cluster::object_store::made_with_another_key;
use crate::error::{ApiError, Problems, list_read, read_problem};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::projects::backups::{ProjectBackups, read_velero, read_with_velero};

/// How many projects are read at the same time.
const CONCURRENCY: usize = 8;
/// How many backups of the whole cluster are searched for deleted projects, newest first.
const SEARCHED: usize = 10;
/// How many times to restore to a project lists, newest first.
const POINTS: usize = 30;
/// How many of them are downloaded at the same time.
const DOWNLOADS: usize = 3;

/// Every project, as the cluster's backups hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ClusterBackupProjects {
    /// The projects, by name.
    pub items: Vec<BackupProject>,
    /// A backup of one of the projects is running.
    pub running: bool,
}

/// A time a project can be restored to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ProjectRestorePoint)]
pub struct RestorePoint {
    /// The backup.
    pub backup: String,
    /// When it ended, else when it started.
    pub at: Timestamp,
    /// Some items failed, so it may not bring everything back.
    pub partial: bool,
    /// The storage location named by this backup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// The schedule that made this backup, when recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// The backup requested file copies and included pods and claims. File contents are
    /// unverified.
    pub fs_backup: bool,
}

/// One project, as the cluster's backups hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupProject {
    /// The project's namespace.
    pub project: String,
    /// When it was created. An older backup may hold another project of the same name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// When the newest succeeded Velero backup that holds it ended. Absent without one, and when
    /// `errors` say why it is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restorable_to: Option<Timestamp>,
    /// The backups it can be restored from, newest first, partly failed ones too.
    pub points: Vec<RestorePoint>,
    /// An active Velero schedule covers it.
    pub scheduled: bool,
    /// Its volumes and databases, with how the backups of each stand.
    pub data: Vec<ProjectData>,
    /// What fails or cannot be read, failing ones first.
    pub targets: Vec<Coverage>,
    /// What could not be read of the project's backups.
    pub errors: Vec<Status>,
}

/// A volume or a database, and how its backups stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectData {
    /// What it is.
    pub target: Target,
    /// How its backups stand.
    pub state: CoverageState,
    /// A provider reported a successful backup of this target.
    pub backed_up: bool,
}

/// The targets that fail or cannot be read, failing ones first.
fn needing_a_look(coverage: Vec<Coverage>) -> Vec<Coverage> {
    let mut targets: Vec<Coverage> = coverage
        .into_iter()
        .filter(|c| matches!(c.state, CoverageState::Failing | CoverageState::Unknown))
        .collect();
    targets.sort_by_key(|c| c.state != CoverageState::Failing);
    targets
}

/// `backup` as a time to restore to; `None` when it left nothing in its store.
fn point(backup: &BackupView) -> Option<RestorePoint> {
    Some(RestorePoint {
        backup: backup.name.clone(),
        at: backup
            .finished_at
            .or_else(|| backup.time())
            .filter(|_| backup.stored())?,
        partial: backup.outcome == Outcome::PartiallyFailed,
        location: backup.location.clone(),
        schedule: backup.schedule.clone(),
        fs_backup: backup.fs_backup,
    })
}

/// `backup` holds the project that was created at `created`. One that started before may hold
/// another project of its name.
fn holds(backup: &BackupView, project: &str, created: Option<Timestamp>) -> bool {
    backup.holds(project) == Holds::Yes
        && created.is_none_or(|created| backup.time().is_some_and(|started| started >= created))
}

/// The newest of `backups` that hold `project`, and the newest complete one when it is older.
fn points_of(
    project: &str,
    created: Option<Timestamp>,
    backups: &[BackupView],
) -> Vec<RestorePoint> {
    let mut held = backups
        .iter()
        .filter(|b| holds(b, project, created))
        .filter_map(point);
    let mut points: Vec<RestorePoint> = held.by_ref().take(POINTS).collect();
    if points.iter().all(|p| p.partial) {
        points.extend(held.find(|p| !p.partial));
    }
    points
}

fn row(
    project: String,
    created_at: Option<Timestamp>,
    read: Result<ProjectBackups, ApiError>,
    velero: &VeleroBackups,
) -> BackupProject {
    let points = points_of(&project, created_at, &velero.backups);
    let restorable_to = points.iter().find(|p| !p.partial).map(|p| p.at);
    let mut errors: Vec<Status> = velero.error.iter().cloned().collect();
    let (coverage, scheduled) = match read {
        Ok(read) => {
            errors.extend(read.errors);
            let scheduled = read
                .schedules
                .iter()
                .any(|s| s.provider == velero::MODULE.id && !s.paused && s.error.is_none());
            (read.coverage, scheduled)
        }
        Err(e) => {
            errors.push(e.0.to_status());
            (Vec::new(), false)
        }
    };
    errors.dedup();
    BackupProject {
        project,
        created_at,
        restorable_to,
        points,
        scheduled,
        data: coverage
            .iter()
            .filter(|c| c.target.kind != TargetKind::Namespace)
            .map(|c| ProjectData {
                target: c.target.clone(),
                state: c.state,
                backed_up: c.backed_up,
            })
            .collect(),
        targets: needing_a_look(coverage),
        errors,
    }
}

fn is_project(namespace: &Namespace) -> bool {
    let labels = namespace.metadata.labels.as_ref();
    labels.is_some_and(|l| l.contains_key(LABEL_PROJECT))
}

/// Every namespace, read as the person.
pub(super) async fn namespaces(
    cluster: &dyn zeabur_kube::Cluster,
) -> Result<Vec<Namespace>, ApiError> {
    cluster.namespaces().await.map_err(|e| {
        read_problem(
            e,
            "the list of namespaces",
            list_read("", "namespaces", None),
        )
    })
}

pub(super) fn live_project(n: &Namespace) -> bool {
    n.metadata.deletion_timestamp.is_none()
        && is_project(n)
        && n.metadata
            .name
            .as_deref()
            .is_some_and(|name| !is_system_namespace(name))
}

/// The adopted projects of `namespaces` with when each was created, by name.
pub(super) fn live_projects(namespaces: Vec<Namespace>) -> Vec<(String, Option<Timestamp>)> {
    let mut projects: Vec<_> = namespaces
        .into_iter()
        .filter(live_project)
        .filter_map(|n| Some((n.metadata.name?, n.metadata.creation_timestamp.map(|t| t.0))))
        .collect();
    projects.sort();
    projects
}

/// Every adopted project with how far back it can be restored and how the backups of its data
/// stand, read as the person. What could not be read of one is in its `errors`.
#[utoipa::path(get, path = "/api/v1/cluster/backups/projects", tag = "cluster",
    operation_id = "listClusterBackupProjects",
    responses((status = 200, body = ClusterBackupProjects), Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterBackupProjects>, ApiError> {
    let components = crate::cluster::catalog::current(&state).await.components;
    let projects = live_projects(namespaces(cluster.as_ref()).await?);
    let at = velero_namespace(cluster.as_ref()).await?;
    let (velero, history) = backup_history(cluster.as_ref(), &at).await?;
    let lists = read_velero(cluster.as_ref(), at, history)
        .await
        .map_err(|e| ApiError::from(e.into_problem("Velero schedules")));
    let now = (state.clock)();
    let read: Vec<_> = futures_util::stream::iter(projects)
        .map(|(name, created)| {
            let cluster = Arc::clone(&cluster);
            let components = Arc::clone(&components);
            let lists = &lists;
            async move {
                let read = match lists {
                    Ok(lists) => {
                        read_with_velero(cluster.as_ref(), &components, &name, now, Some(lists))
                            .await
                    }
                    Err(error) => Err(error.clone()),
                };
                (name, created, read)
            }
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    let running = read
        .iter()
        .filter_map(|(_, _, r)| r.as_ref().ok())
        .flat_map(|p| &p.coverage)
        .flat_map(|c| &c.points)
        .any(|r| r.outcome == Outcome::Running);
    let items = read
        .into_iter()
        .map(|(name, created, read)| row(name, created, read, &velero))
        .collect();
    Ok(Json(ClusterBackupProjects { items, running }))
}

/// The projects only the backups still hold.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeletedProjects {
    /// The projects, by name.
    pub items: Vec<DeletedProject>,
    /// How many backups were searched.
    pub searched: usize,
    /// How many backups can be restored; older ones than those searched may hold more projects.
    pub total: usize,
    /// The oldest backup, or one of those searched, was made with another backup key than the
    /// location has now, so Velero cannot restore it.
    pub other_key: bool,
    /// Why some of them could not be searched.
    pub errors: Vec<Status>,
}

/// A project that no longer exists. It comes back under its own name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DeletedProject {
    /// Its name.
    pub project: String,
    /// The times it can be restored to, newest first.
    pub points: Vec<RestorePoint>,
}

/// The namespaces whose project `backup` holds: those it names, or, when it covers every namespace
/// or names them by a pattern, those in Velero's list of its objects.
async fn held(
    state: AppState,
    cluster: Arc<dyn zeabur_kube::Cluster>,
    backup: BackupView,
) -> Result<Vec<String>, ApiError> {
    let spec = backup.spec.unwrap_or_default();
    match spec.holds_whole_projects() {
        Holds::Yes => {}
        Holds::No => return Ok(Vec::new()),
        Holds::Unclear => {
            let error = velero::unclear(&velero::BACKUPS, &backup.name);
            return Err(ApiError::from(Problem::new(
                Kind::from_status(&error.reason, error.code),
                error.message,
            )));
        }
    }
    if let Some(named) = spec.named_namespaces() {
        return Ok(named);
    }
    let mut list = backup_download::resource_list(&state, cluster.as_ref(), &backup.name).await?;
    Ok(list.remove("v1/Namespace").unwrap_or_default())
}

/// The projects that no longer exist and that a backup can still bring back, read as the person,
/// who must be able to create a `DownloadRequest` in Velero's namespace. Searches the ten newest
/// backups that finished.
#[utoipa::path(get, path = "/api/v1/cluster/backups/deleted-projects", tag = "cluster",
    operation_id = "listDeletedBackupProjects",
    responses((status = 200, body = DeletedProjects), Problems<401>, Problems<403>))]
pub(crate) async fn deleted(
    State(state): State<AppState>,
    Person(person): Person,
) -> Result<Json<DeletedProjects>, ApiError> {
    let cluster = person.as_ref();
    let velero = velero_backups(cluster).await?;
    let live = names(namespaces(cluster).await?);
    let finished: Vec<(BackupView, RestorePoint)> = velero
        .backups
        .into_iter()
        .filter_map(|b| point(&b).map(|p| (b, p)))
        .collect();
    let total = finished.len();
    // A key is changed for the backups that follow, so the oldest one tells whether any needs the
    // earlier key. The search below may read nothing of it: it may be older than those searched,
    // or name its namespaces itself.
    let oldest = finished.last().map(|(b, _)| b.name.clone());
    let newest: Vec<_> = finished.into_iter().take(SEARCHED).collect();
    let searched = newest.len();
    let (gone, oldest) = tokio::join!(gone_in(&state, &person, newest, &live), async {
        match &oldest {
            Some(name) => backup_download::resource_list(&state, cluster, name)
                .await
                .err(),
            None => None,
        }
    });
    let (items, failed) = gone;
    let (other_key, failed): (Vec<_>, Vec<_>) = failed
        .into_iter()
        .chain(oldest)
        .partition(made_with_another_key);
    let mut errors: Vec<Status> = Vec::new();
    for error in velero
        .error
        .into_iter()
        .chain(failed.iter().map(|e| e.0.to_status()))
    {
        if !errors.contains(&error) {
            errors.push(error);
        }
    }
    Ok(Json(DeletedProjects {
        items,
        searched,
        total,
        other_key: !other_key.is_empty(),
        errors,
    }))
}

fn names(namespaces: Vec<Namespace>) -> BTreeSet<String> {
    namespaces
        .into_iter()
        .filter_map(|n| n.metadata.name)
        .collect()
}

/// The projects `backups` hold that are not in `live`, by name, and why a backup could not be
/// searched.
async fn gone_in(
    state: &AppState,
    person: &Arc<dyn zeabur_kube::Cluster>,
    backups: Vec<(BackupView, RestorePoint)>,
    live: &BTreeSet<String>,
) -> (Vec<DeletedProject>, Vec<ApiError>) {
    let read: Vec<_> = futures_util::stream::iter(backups)
        .map(|(backup, point)| {
            let held = held(state.clone(), Arc::clone(person), backup);
            async move { (point, held.await) }
        })
        .buffered(DOWNLOADS)
        .collect()
        .await;
    let mut errors: Vec<ApiError> = Vec::new();
    let mut gone: BTreeMap<String, Vec<RestorePoint>> = BTreeMap::new();
    for (point, held) in read {
        match held {
            Ok(names) => {
                for name in names {
                    if !is_system_namespace(&name) && !live.contains(&name) {
                        gone.entry(name).or_default().push(point.clone());
                    }
                }
            }
            Err(e) => errors.push(e),
        }
    }
    let mut newest: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, points) in &gone {
        if let Some(point) = points.first() {
            newest
                .entry(point.backup.clone())
                .or_default()
                .push(name.clone());
        }
    }
    let mut projects = BTreeSet::new();
    for (backup, names) in newest {
        match backup_download::namespaces(state, person.as_ref(), &backup, names).await {
            Ok(found) => projects.extend(
                found
                    .into_iter()
                    .filter(is_project)
                    .filter_map(|n| n.metadata.name),
            ),
            Err(e) => errors.push(e),
        }
    }
    let items = gone
        .into_iter()
        .filter(|(name, _)| projects.contains(name))
        .map(|(project, points)| DeletedProject { project, points })
        .collect();
    (items, errors)
}

/// What one backup can bring back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BackupHolds {
    /// The backup as a time to restore to.
    pub point: RestorePoint,
    /// The projects that exist, by name. Each comes back as a new project beside it.
    pub live: Vec<String>,
    /// The projects that no longer exist, by name. Each comes back under its own name.
    pub deleted: Vec<String>,
    /// Why the projects that no longer exist could not be looked for.
    pub errors: Vec<Status>,
}

/// The projects `backup` can bring back, read as the person. `404` for a backup that Velero does
/// not hold, or that left nothing to restore; `409` for one made with another backup key.
#[utoipa::path(get, path = "/api/v1/cluster/backups/{backup}/projects", tag = "cluster",
    operation_id = "listProjectsOfClusterBackup",
    params(("backup" = String, Path, description = "The backup")),
    responses((status = 200, body = BackupHolds), Problems<401>, Problems<403>, Problems<404>, Problems<409>))]
pub(crate) async fn of_backup(
    State(state): State<AppState>,
    Person(person): Person,
    Path(name): Path<String>,
) -> Result<Json<BackupHolds>, ApiError> {
    let velero = velero_backups(person.as_ref()).await?;
    let Some((backup, point)) = velero
        .backups
        .into_iter()
        .find(|b| b.name == name)
        .and_then(|b| point(&b).map(|p| (b, p)))
    else {
        return Err(ApiError::from(velero.error.map_or_else(
            || {
                Problem::new(
                    Kind::NotFound,
                    format!("Velero has no finished backup {name:?}."),
                )
            },
            |e| Problem::new(Kind::from_status(&e.reason, e.code), e.message),
        )));
    };
    let namespaces = namespaces(person.as_ref()).await?;
    let live = live_projects(namespaces.clone())
        .into_iter()
        .filter(|(project, created)| holds(&backup, project, *created))
        .map(|(project, _)| project)
        .collect();
    let (deleted, errors) = gone_in(
        &state,
        &person,
        vec![(backup, point.clone())],
        &names(namespaces),
    )
    .await;
    if let Some(error) = errors.iter().find(|e| made_with_another_key(e)) {
        return Err(error.clone());
    }
    Ok(Json(BackupHolds {
        point,
        live,
        deleted: deleted.into_iter().map(|d| d.project).collect(),
        errors: errors.iter().map(|e| e.0.to_status()).collect(),
    }))
}
