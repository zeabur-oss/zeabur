//! The backups capability in the API: `GET /projects/{p}/backups`, one route for every backup
//! provider this build has (K8up, Velero, CloudNativePG; see `zeabur_modules::backups`).
//!
//! Each provider's objects are read as the person: K8up's and CloudNativePG's in the project's
//! namespace, Velero's cluster-wide (they live in Velero's own namespace). A provider whose API
//! is not served has `error` `404 NotFound`. A refused read is in `errors` and the provider's
//! `error`, and each target that provider can back up is `unknown` with the refusal as its
//! reason. The other targets stand.
//!
//! This is its own route, not part of the project document, so that pages which do not show
//! backups do not pay for its LISTs on every refresh.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::{ObjectKey, OwnerGraph, Snapshot};
use zeabur_kube::k8s_openapi::api::apps::v1::StatefulSet;
use zeabur_kube::k8s_openapi::api::core::v1::PersistentVolumeClaim;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_modules::backups::{self, Coverage, Findings, Schedule, Target, Unread};
use zeabur_modules::databases::Database;
use zeabur_modules::{Module, Reading};

use crate::cluster::backups::Velero;
use crate::cluster::s3_destinations;
use crate::error::{ApiError, Problems, list_of, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::databases;

/// The keys of the bucket.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BackupKeys {
    /// Keys the person typed.
    #[serde(rename_all = "camelCase")]
    Typed {
        /// The access key ID.
        access_key: String,
        /// The secret access key.
        secret_key: String,
    },
    /// The keys of a saved S3 destination, which the apply copies.
    Destination {
        /// The destination's name.
        name: String,
    },
}

/// `<name>-<UTC time to the second>`.
pub(super) fn backup_name(name: &str, now: Timestamp) -> String {
    format!("{name}-{}", now.strftime("%Y%m%d-%H%M%S"))
}

/// One backup provider of this build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupProvider {
    /// The module (`k8up`).
    pub module: String,
    /// Why its objects could not be read: `404 NotFound` when its API is not served, the
    /// refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The catalogue component that provides it, what to install when it is not installed.
    pub component: Option<zeabur_catalog::ComponentRef>,
}

/// A project's backups across providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBackups {
    /// One row per claim, then per database, then the namespace. A database's claims have no
    /// row of their own: they are backed up with the database.
    pub coverage: Vec<Coverage>,
    /// Volumes and databases without a known active schedule.
    pub unscheduled: Vec<Target>,
    /// Every schedule that covers something of the project.
    pub schedules: Vec<Schedule>,
    /// The providers this build has.
    pub providers: Vec<BackupProvider>,
    /// What the cluster's Velero backups do for the project; absent when Velero could not be
    /// read, or its backups do not say whether they hold the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cluster: Option<ClusterCoverage>,
    /// The S3 destination each Secret's keys were copied from, by the Secret's name; empty
    /// where the person may not list Secrets.
    pub keys_from: BTreeMap<String, String>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// What the cluster's Velero backups do for one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClusterCoverage {
    /// Velero is not installed.
    NoVelero,
    /// No active Velero schedule covers the project.
    NotCovered,
    /// A schedule covers it, and no backup of it has run yet.
    Waiting,
    /// The newest Velero backup of the project.
    Last {
        /// When it finished, else when it started.
        #[serde(skip_serializing_if = "Option::is_none")]
        at: Option<Timestamp>,
        /// How it went.
        outcome: backups::Outcome,
    },
}

/// What Velero does for the project, from its namespace's coverage row.
fn cluster_coverage(
    providers: &[BackupProvider],
    coverage: &[Coverage],
) -> Option<ClusterCoverage> {
    let velero = providers
        .iter()
        .find(|p| p.module == zeabur_modules::velero::MODULE.id)?;
    match &velero.error {
        Some(error) if error.is_not_found() => return Some(ClusterCoverage::NoVelero),
        Some(_) => return None,
        None => {}
    }
    let row = coverage
        .iter()
        .find(|c| c.target.kind == backups::TargetKind::Namespace);
    if let Some(run) = row
        .and_then(Coverage::last)
        .filter(|r| r.provider == zeabur_modules::velero::MODULE.id)
    {
        return Some(ClusterCoverage::Last {
            at: run.finished_at.or(run.started_at),
            outcome: run.outcome,
        });
    }
    if row.is_some_and(|r| !r.errors.is_empty()) {
        return None;
    }
    let prefix = format!("{}:", zeabur_modules::velero::MODULE.id);
    Some(
        if row.is_some_and(|r| r.scheduled_by.iter().any(|s| s.starts_with(&prefix))) {
            ClusterCoverage::Waiting
        } else {
            ClusterCoverage::NotCovered
        },
    )
}

/// Reads `resources` of one module; the objects of each, or why one could not be read.
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
pub(crate) async fn read_all<const N: usize>(
    cluster: &dyn Cluster,
    reads: [&zeabur_modules::Read; N],
    namespace: Option<&str>,
    unreadable: &mut Vec<Status>,
) -> Result<Result<[Vec<DynamicObject>; N], Status>, ClusterError> {
    let mut out: [Vec<DynamicObject>; N] = std::array::from_fn(|_| Vec::new());
    for (slot, read) in out.iter_mut().zip(reads) {
        match crate::cluster::modules::read_in(cluster, read, namespace).await? {
            Reading::Objects(objects) => *slot = objects,
            Reading::NotInstalled(absent) => return Ok(Err(absent)),
            Reading::Refused(refusal) => {
                unreadable.push(refusal.clone());
                return Ok(Err(refusal));
            }
        }
    }
    Ok(Ok(out))
}

pub(crate) fn provider(
    catalogue: &[zeabur_catalog::Component],
    module: &Module,
    error: Option<Status>,
) -> BackupProvider {
    BackupProvider {
        module: module.id.to_owned(),
        error,
        component: crate::cluster::modules::component(catalogue, module),
    }
}

/// What the providers found, and their states.
#[derive(Default)]
struct Gathered {
    findings: Vec<Findings>,
    providers: Vec<BackupProvider>,
    databases: Vec<Database>,
    unreadable: Vec<Status>,
}

/// Velero works in its own namespaces. The same lists cover every project in this request.
#[derive(Default)]
#[expect(
    clippy::disallowed_types,
    reason = "Velero projects each list of module objects for a different namespace"
)]
pub(crate) struct VeleroLists {
    servers: Vec<[Vec<DynamicObject>; 2]>,
    error: Option<Status>,
    unreadable: Vec<Status>,
}

pub(crate) async fn read_velero(
    cluster: &dyn Cluster,
    at: Velero,
    history: Option<Reading<Status>>,
) -> Result<VeleroLists, ClusterError> {
    use zeabur_modules::velero;
    let mut lists = VeleroLists::default();
    let namespaces = match at {
        Velero::NotInstalled(absent) => {
            lists.error = Some(absent);
            return Ok(lists);
        }
        Velero::Refused(refusal) => {
            lists.unreadable.push(refusal.clone());
            lists.error = Some(refusal);
            return Ok(lists);
        }
        Velero::In(namespace) => vec![namespace],
        Velero::Several(namespaces) => namespaces,
    };
    let mut history = history;
    for namespace in &namespaces {
        let schedules = read_all(
            cluster,
            [&velero::SCHEDULES],
            Some(namespace),
            &mut lists.unreadable,
        )
        .await?;
        let [schedules] = match schedules {
            Ok(found) => found,
            Err(error) => {
                lists.error = Some(error);
                continue;
            }
        };
        let runs = match history.take() {
            Some(runs) => runs,
            None => {
                crate::cluster::modules::read_in(cluster, &velero::BACKUPS, Some(namespace)).await?
            }
        };
        match runs {
            Reading::Objects(runs) => lists.servers.push([schedules, runs]),
            Reading::NotInstalled(error) => lists.error = Some(error),
            Reading::Refused(error) => {
                lists.unreadable.push(error.clone());
                lists.error = Some(error);
            }
        }
    }
    Ok(lists)
}

fn add_velero(
    g: &mut Gathered,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    names: &[String],
    velero: &VeleroLists,
) {
    g.unreadable.extend_from_slice(&velero.unreadable);
    for [schedules, runs] in &velero.servers {
        g.findings.push(zeabur_modules::velero::findings(
            project, schedules, runs, names,
        ));
    }
    g.providers.push(provider(
        catalogue,
        &zeabur_modules::velero::MODULE,
        velero.error.clone(),
    ));
}

/// Reads every provider this build has, as the person.
async fn gather(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    claims: &[ObjectMeta],
    names: &[String],
    velero: &VeleroLists,
    now: Timestamp,
) -> Result<Gathered, ClusterError> {
    let mut g = Gathered::default();
    let unreadable = &mut g.unreadable;
    {
        use zeabur_modules::k8up;
        let state = match read_all(
            cluster,
            [&k8up::SCHEDULES, &k8up::BACKUPS],
            Some(project),
            unreadable,
        )
        .await?
        {
            Ok([schedules, runs]) => {
                let volumes: Vec<k8up::Volume> = claims
                    .iter()
                    .map(|c| k8up::Volume {
                        name: c.name.clone().unwrap_or_default(),
                        labels: c.labels.clone().unwrap_or_default(),
                        annotations: c.annotations.clone().unwrap_or_default(),
                        created_at: c.creation_timestamp.as_ref().map(|t| t.0),
                    })
                    .collect();
                let snapshots =
                    read_all(cluster, [&k8up::SNAPSHOTS], Some(project), unreadable).await?;
                let snapshots = snapshots.as_ref().map(|[found]| found.as_slice());
                g.findings
                    .push(k8up::restorable(&schedules, snapshots, &volumes));
                g.findings
                    .push(k8up::findings(project, &schedules, &runs, &volumes));
                None
            }
            Err(error) => Some(error),
        };
        g.providers.push(provider(catalogue, &k8up::MODULE, state));
    }
    add_velero(&mut g, catalogue, project, names, velero);
    let refused = g.providers.iter().filter_map(|p| {
        let error = p.error.as_ref().filter(|e| e.is_refusal())?;
        Some(Findings {
            unread: vec![Unread::of(&p.module, error.clone())],
            ..Findings::default()
        })
    });
    g.findings.extend(refused);
    let found = databases::read_found(cluster, catalogue, project, |p| p.backups.is_some()).await?;
    g.unreadable.extend(found.errors);
    g.databases = found.items;
    databases::add_standings(&mut g.databases, &found.operators, now);
    for operator in found.operators {
        let refused = operator.backups_error.filter(Status::is_refusal);
        g.findings.extend(
            g.databases
                .iter()
                .filter(|d| d.provider == operator.module)
                .map(|d| d.backup_findings(refused.as_ref())),
        );
        if operator.module == zeabur_modules::cloudnative_pg::MODULE.id {
            g.providers.push(BackupProvider {
                module: operator.module,
                error: operator.error.or(refused),
                component: operator.component,
            });
        }
    }

    Ok(g)
}

/// The names of the claims that are volumes and not a database's: a claim whose owners lead to a
/// database operator's object ([`OwnerGraph::database`]) is backed up with that database. When
/// the StatefulSets cannot be read (named in `unreadable`), a claim from a claim template counts
/// as a volume.
async fn volumes(
    cluster: &dyn Cluster,
    project: &str,
    claims: &[ObjectMeta],
    unreadable: &mut Vec<Status>,
) -> Result<Vec<String>, ClusterError> {
    let stateful_sets = match cluster.list::<StatefulSet>(Some(project)).await {
        Ok(sets) => sets,
        Err(error) => {
            unreadable.push(
                error
                    .into_unreadable(list_of::<StatefulSet>(Some(project)))?
                    .into(),
            );
            Vec::new()
        }
    };
    let snapshot = Snapshot {
        namespace: project.to_owned(),
        stateful_sets,
        persistent_volume_claims: claims
            .iter()
            .map(|metadata| PersistentVolumeClaim {
                metadata: metadata.clone(),
                ..PersistentVolumeClaim::default()
            })
            .collect(),
        ..Snapshot::default()
    };
    let graph = OwnerGraph::new(&snapshot);
    Ok(snapshot
        .persistent_volume_claims
        .iter()
        .filter(|claim| graph.database(&ObjectKey::of(*claim)).is_none())
        .filter_map(|claim| claim.metadata.name.clone())
        .collect())
}

/// Backups of a project: which claims, databases and the namespace a schedule covers, and how
/// the latest runs went, read as the person. A schedule describes what was requested.
/// A snapshot or operator result is separate evidence. Zeabur does not test restores.
#[utoipa::path(get, path = "/api/v1/projects/{project}/backups", tag = "projects",
    operation_id = "getProjectBackups",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectBackups), Problems<403>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectBackups>, ApiError> {
    read(
        cluster.as_ref(),
        &crate::cluster::catalog::current(&state).await.components,
        &project,
        (state.clock)(),
    )
    .await
    .map(Json)
}

/// The backups of `project`, read as the person (the answer of [`get`]; also what the backup
/// gap rules look at).
pub(crate) async fn read(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    now: Timestamp,
) -> Result<ProjectBackups, ApiError> {
    read_with_velero(cluster, catalogue, project, now, None).await
}

pub(crate) async fn read_with_velero(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    now: Timestamp,
    shared: Option<&VeleroLists>,
) -> Result<ProjectBackups, ApiError> {
    let project = project.to_owned();
    let failed = |e: ClusterError| ApiError::from(e.into_problem(&format!("backups of {project}")));
    let claims = cluster
        .list_metadata(
            &ResourceRef::new("", "v1", "persistentvolumeclaims", "PersistentVolumeClaim"),
            Some(&project),
        )
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("backups of {project}"),
                list_read("", "persistentvolumeclaims", Some(&project)),
            )
        })?
        .unwrap_or_default();
    let names: Vec<String> = claims.iter().filter_map(|c| c.name.clone()).collect();
    let own;
    let velero = if let Some(lists) = shared {
        lists
    } else {
        let at = crate::cluster::backups::velero_namespace(cluster).await?;
        own = read_velero(cluster, at, None).await.map_err(failed)?;
        &own
    };
    let Gathered {
        findings,
        providers,
        databases,
        mut unreadable,
    } = gather(cluster, catalogue, &project, &claims, &names, velero, now)
        .await
        .map_err(failed)?;
    let volumes = volumes(cluster, &project, &claims, &mut unreadable)
        .await
        .map_err(failed)?;

    let mut targets: Vec<Target> = databases.iter().map(Database::backup_target).collect();
    targets.sort();
    let targets = backups::targets(&project, &volumes, &targets);
    let mut coverage = backups::coverage(now, &targets, &findings);
    for database in databases {
        let target = database.backup_target();
        if let Some(row) = coverage.iter_mut().find(|c| c.target == target) {
            row.standing = Some(database.backups.standing);
            row.store = database.backups.store;
        }
    }
    let unscheduled = backups::unscheduled(&coverage)
        .into_iter()
        .map(|c| c.target.clone())
        .collect();
    let mut schedules: Vec<Schedule> = findings.iter().flat_map(|f| f.schedules.clone()).collect();
    schedules.sort_by(|a, b| (&a.provider, &a.name).cmp(&(&b.provider, &b.name)));
    // A schedule that names no database is read once for each.
    schedules.dedup();
    let keys_from = cluster
        .list_metadata(
            &ResourceRef::new("", "v1", "secrets", "Secret"),
            Some(&project),
        )
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
        .iter()
        .filter_map(|meta| Some((meta.name.clone()?, s3_destinations::copied_from(meta)?)))
        .collect();
    Ok(ProjectBackups {
        cluster: cluster_coverage(&providers, &coverage),
        coverage,
        unscheduled,
        schedules,
        providers,
        keys_from,
        errors: unreadable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_is_named_for_the_claim_and_the_utc_second() {
        let now: Timestamp = "2026-12-08T09:05:03.250Z".parse().unwrap();
        assert_eq!(backup_name("data", now), "data-20261208-090503");
    }
}
