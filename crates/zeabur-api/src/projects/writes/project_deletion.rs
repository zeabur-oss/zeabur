//! Deleting a project (`deleteProject`): what its plan reads, and the order its apply writes in.
//! See `zeabur_plan::ProjectDeletion` for what the plan says.
//!
//! The plan reads as the person: the Namespace, the objects in it, the database objects of each
//! operator this build knows, and the `StorageClass`es and the bound PersistentVolumes (for what
//! happens to the data), and the backups a store holds of the project, with the S3 endpoint of
//! each store: the `databases` route's read, K8up's `Snapshot`s and Velero's `Backup`s.
//! A read the person may not make leaves its part out; a refused read of database objects is told
//! as a right the person lacks.
//!
//! The apply dry-runs every write, then deletes the database objects in the foreground, waits up
//! to [`DATABASE_WAIT`] for them and their pods to go, deletes the Namespace, and
//! last deletes the person's tools pods for the project with Zeabur's service account. The wait
//! ends early when they are gone; past the deadline the Namespace is deleted all the
//! same, and the namespace controller deletes what is left.
//!
//! A force deletion (`forceDeleteProject`) reads, as the person, the Namespace and the objects
//! with finalizers the namespace controller waits on (the `namespace::deleting` module). Its plan
//! patches only those objects and is applied like any other.

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::StreamExt as _;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeSpec, Pod};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef, WriteRequest};
use zeabur_modules::databases::PROVIDERS;
use zeabur_modules::{Reading, k8up, velero};
use zeabur_plan::json::{meta_of, read_at};
use zeabur_plan::terminal::{self as plans, ToolsScope};
use zeabur_plan::{
    BackupKind, BackupStore, DeletionInput, Input, Plan, PlanRequest, ProjectBackup, ProjectObject,
    Reads, Target, Warning,
};

use super::terminal::{self, Planner};
use super::{Applied, ReviewedWrite, plan_problem, refusal, refused, write_request};
use crate::error::{ApiError, get_read, project_read, read_problem};
use crate::projects::namespace::held_objects;
use crate::projects::snapshot;
use crate::settings::Settings;

/// The longest the apply waits for the database objects to go before it deletes the Namespace.
const DATABASE_WAIT: Duration = Duration::from_secs(60);

/// Zeabur's own namespaces, which are never deleted as a project: its own, its members', its
/// terminals'.
pub(super) fn zeabur_namespaces(settings: &Settings) -> Vec<String> {
    let mut out: Vec<String> = settings.namespace.iter().cloned().collect();
    out.push(settings.identity.namespace.clone());
    out.push(settings.terminal.namespace.clone());
    out
}

/// The plan that deletes `project`.
pub(super) async fn compute(
    planner: &Planner<'_>,
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    now: &str,
    read_at: Timestamp,
    zeabur_namespaces: Vec<String>,
) -> Result<Plan, ApiError> {
    let namespaces = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let what = format!("namespace {project}");
    let namespace = cluster
        .get_object(&namespaces, None, project)
        .await
        .map_err(|e| read_problem(e, &what, get_read("", "namespaces", None, project)))?
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&what)))?;
    let objects = cluster
        .namespace_objects(project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    let (snapshot, unread_objects) = snapshot(objects, read_at);
    let mut unreadable = Vec::new();
    let services_unread = unread_objects.iter().any(|u| u.resource() == "services");
    unreadable.extend(
        unread_objects
            .iter()
            .filter(|u| u.resource() == "services")
            .map(|u| refused_list(u, Some(project))),
    );
    let databases = databases(cluster, project, &mut unreadable).await?;
    let (class_reclaim, default_class) = classes(cluster).await?;
    let reclaim_policies = volume_reclaim(cluster, &snapshot).await?;
    let tools_namespace = planner.settings.namespace.clone();
    let tools_pods = tools_pods(planner, cluster, project)
        .await
        .into_iter()
        .filter_map(|p| p.metadata.name)
        .collect();
    let backups = backups(cluster, project, read_at, &mut unreadable).await?;
    let deletion = DeletionInput {
        zeabur_namespaces,
        databases,
        class_reclaim,
        default_class,
        tools_namespace,
        tools_pods,
        backups,
        services_unread,
        ..DeletionInput::default()
    };
    let mut plan = zeabur_plan::plan(
        Input {
            reads: Reads {
                namespace: namespace.as_ref(),
                deletion: Some(&deletion),
                reclaim_policies: &reclaim_policies,
                ..Reads::default()
            },
            ..Input::new(&snapshot, now)
        },
        request,
    )
    .map_err(plan_problem)?;
    let mut wanted = vec![Denied::new("delete", "", "namespaces", None, Some(project))];
    for database in &deletion.databases {
        wanted.push(Denied::new(
            "delete",
            &database.resource.group,
            &database.resource.resource,
            Some(project),
            meta_of(&database.object)?.name.as_deref(),
        ));
    }
    let mut missing = terminal::denied(cluster, wanted).await;
    missing.extend(unreadable);
    if !missing.is_empty() {
        plan.warnings
            .push(Warning::RightsMissing { rights: missing });
    }
    Ok(plan)
}

/// The plan that removes the finalizers holding `project`'s Namespace.
#[expect(
    clippy::disallowed_methods,
    reason = "a plan write carries the raw object of any kind"
)]
pub(super) async fn compute_force(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    now: &str,
    zeabur_namespaces: Vec<String>,
) -> Result<Plan, ApiError> {
    let namespaces = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let what = format!("namespace {project}");
    let Some(found) = cluster
        .get_object(&namespaces, None, project)
        .await
        .map_err(|e| read_problem(e, &what, get_read("", "namespaces", None, project)))?
    else {
        return Err(ApiError::from(Problem::new(
            Kind::NotFound,
            format!("There is no namespace named {project}."),
        )));
    };
    let objects = held_objects(cluster, project, &found).await;
    let mut held = Vec::new();
    let mut wanted = Vec::new();
    for (resource, object) in objects {
        let name = object.metadata.name.clone();
        let mut object = serde_json::to_value(object).map_err(|e| {
            ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&resource.kind))
        })?;
        if let Some(map) = object.as_object_mut() {
            map.entry("kind")
                .or_insert_with(|| resource.kind.clone().into());
        }
        wanted.push(Denied::new(
            "patch",
            &resource.group,
            &resource.resource,
            Some(project),
            name.as_deref(),
        ));
        held.push(ProjectObject {
            resource: zeabur_plan::ResourceRef {
                group: resource.group,
                version: resource.version,
                resource: resource.resource,
            },
            object,
        });
    }
    let namespace = serde_json::to_value(found)
        .map_err(|e| ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&what)))?;
    let deletion = DeletionInput {
        zeabur_namespaces,
        held,
        ..DeletionInput::default()
    };
    let snapshot = zeabur_graph::Snapshot::default();
    let mut plan = zeabur_plan::plan(
        Input {
            reads: Reads {
                namespace: Some(&namespace),
                deletion: Some(&deletion),
                ..Reads::default()
            },
            ..Input::new(&snapshot, now)
        },
        request,
    )
    .map_err(plan_problem)?;
    let missing = terminal::denied(cluster, wanted).await;
    if !missing.is_empty() {
        plan.warnings
            .push(Warning::RightsMissing { rights: missing });
    }
    Ok(plan)
}

/// The project's database objects. A kind whose list is refused is left out, and its `list` right
/// named in `unreadable`.
#[expect(
    clippy::disallowed_methods,
    reason = "a plan write carries the raw object of any kind"
)]
async fn databases(
    cluster: &dyn Cluster,
    project: &str,
    unreadable: &mut Vec<Denied>,
) -> Result<Vec<ProjectObject>, ApiError> {
    let mut out = Vec::new();
    // Zeabur deletes the databases it manages; it leaves the others to their owners.
    for read in PROVIDERS
        .iter()
        .filter(|p| !p.unmanaged)
        .map(|p| &p.clusters)
    {
        let objects = match crate::cluster::modules::read_in(cluster, read, Some(project))
            .await
            .map_err(|e| ApiError::from(e.into_problem(&format!("databases of {project}"))))?
        {
            Reading::Objects(objects) => objects,
            Reading::NotInstalled(_) => continue,
            Reading::Refused(_) => {
                unreadable.push(Denied::new(
                    "list",
                    read.group,
                    read.resource,
                    Some(project),
                    None,
                ));
                continue;
            }
        };
        if objects.is_empty() {
            continue;
        }
        for object in objects {
            let mut object = serde_json::to_value(object).map_err(|e| {
                ApiError::from(ClusterError::Decode(e.to_string()).into_problem(read.kind))
            })?;
            if let Some(map) = object.as_object_mut() {
                map.entry("kind").or_insert_with(|| read.kind.into());
            }
            out.push(ProjectObject {
                resource: zeabur_plan::ResourceRef {
                    group: read.group.to_owned(),
                    version: read.version.to_owned(),
                    resource: read.resource.to_owned(),
                },
                object,
            });
        }
    }
    Ok(out)
}

/// What an unreadable database or backup holds is unknown, so the count of what the deletion
/// loses would be a guess: refuse, naming the object.
fn refuse_unreadable(databases: &[zeabur_modules::databases::Database]) -> Result<(), ApiError> {
    let Some(database) = databases
        .iter()
        .find(|d| d.unread().is_some() || d.backups.runs.iter().any(|r| r.error.is_some()))
    else {
        return Ok(());
    };
    let reason = database
        .unread()
        .map(ToString::to_string)
        .or_else(|| {
            database
                .backups
                .runs
                .iter()
                .find_map(|r| r.error.as_ref().map(ToString::to_string))
        })
        .unwrap_or_default();
    Err(ApiError::from(Problem::new(
        Kind::Conflict,
        format!(
            "Database {} has an object that does not read as its definition, so Zeabur cannot tell which backups the deletion loses: {reason}",
            database.name
        ),
    )))
}

/// The backups of `databases` the deletion may lose: where each is stored. A backup field that
/// does not read leaves what a database stores, and where, unknown: the review says so, and the
/// deletion is not refused.
fn database_backups(databases: &[zeabur_modules::databases::Database]) -> Vec<ProjectBackup> {
    let mut out = Vec::new();
    for database in databases
        .iter()
        .filter(|d| d.backups.stored || !d.backups.errors.is_empty())
    {
        let mut stores: Vec<BackupStore> = if database.backups.endpoints.is_empty() {
            vec![BackupStore::Unknown]
        } else {
            database
                .backups
                .endpoints
                .iter()
                .map(|e| e.clone().map_or(BackupStore::Aws, BackupStore::Endpoint))
                .collect()
        };
        if !database.backups.errors.is_empty() && !stores.contains(&BackupStore::Unknown) {
            stores.push(BackupStore::Unknown);
        }
        out.extend(stores.into_iter().map(|store| ProjectBackup {
            kind: BackupKind::Database,
            name: database.name.clone(),
            store,
        }));
    }
    out
}

/// The project's backups that a store holds: a database's ([`Backups::stored`]), once per store
/// it may be in (none when no store could be read, so an unread store never counts as kept
/// outside); a volume's, from K8up's `Snapshot`s, once per claim and endpoint, also when its
/// schedule is gone ([`k8up::stored`]); the project's own, from every Velero `Backup` that covers
/// it, or that does not read and so may ([`velero::stored`]). A refused read leaves its backups
/// out, and its right is named in `unreadable`.
///
/// [`Backups::stored`]: zeabur_modules::databases::Backups::stored
async fn backups(
    cluster: &dyn Cluster,
    project: &str,
    now: Timestamp,
    unreadable: &mut Vec<Denied>,
) -> Result<Vec<ProjectBackup>, ApiError> {
    let mut out = Vec::new();
    if let Some(databases) = allowed(
        crate::projects::databases::read(cluster, &[], project, now).await,
        unreadable,
    )? {
        unreadable.extend(
            databases
                .errors
                .iter()
                .map(|u| refused_list(u, Some(project))),
        );
        refuse_unreadable(&databases.items)?;
        out.extend(database_backups(&databases.items));
    }
    let snapshots = crate::cluster::modules::read_in(cluster, &k8up::SNAPSHOTS, Some(project))
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("K8up snapshots of {project}"))))?;
    match snapshots {
        Reading::Objects(snapshots) => {
            let mut unread = Vec::new();
            out.extend(k8up::stored(&snapshots, &mut unread).into_iter().map(|s| {
                ProjectBackup {
                    kind: BackupKind::Volume,
                    name: s.claim,
                    store: s
                        .endpoint
                        .map_or(BackupStore::Unknown, BackupStore::Endpoint),
                }
            }));
            out.extend(unread.into_iter().map(|n| ProjectBackup {
                kind: BackupKind::Volume,
                name: n.name,
                store: BackupStore::Unknown,
            }));
        }
        Reading::NotInstalled(_) => {}
        Reading::Refused(refusal) => unreadable.push(refused_list(&refusal, Some(project))),
    }
    let velero = crate::cluster::modules::read_in(cluster, &velero::BACKUPS, None)
        .await
        .map_err(|e| ApiError::from(e.into_problem("Velero backups")))?;
    match velero {
        Reading::Objects(backups) => {
            let mut unread = Vec::new();
            if velero::stored(project, &backups, &mut unread) || !unread.is_empty() {
                out.push(ProjectBackup {
                    kind: BackupKind::Project,
                    name: project.to_owned(),
                    store: BackupStore::Unknown,
                });
            }
        }
        Reading::NotInstalled(_) => {}
        Reading::Refused(refusal) => unreadable.push(refused_list(&refusal, None)),
    }
    Ok(out)
}

/// The `list` right a partial read was refused, from its resource
/// (`objectstores.barmancloud.cnpg.io`), in `namespace` or cluster-wide.
fn refused_list(unread: &zeabur_core::problem::Status, namespace: Option<&str>) -> Denied {
    let details = unread.details.as_deref().cloned().unwrap_or_default();
    let (resource, group) = (details.kind.as_str(), details.group.as_str());
    Denied::new("list", group, resource, namespace, None)
}

/// What a read found, or nothing when it was refused, its right named in `unreadable`.
fn allowed<T>(
    result: Result<T, ApiError>,
    unreadable: &mut Vec<Denied>,
) -> Result<Option<T>, ApiError> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(ApiError(problem)) if problem.kind == Kind::Forbidden => {
            unreadable.extend(problem.denied);
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

/// The `reclaimPolicy` of each `StorageClass` (`Delete` when it sets none, as kube-apiserver
/// defaults it), and the default class; nothing when the person may not list them.
async fn classes(
    cluster: &dyn Cluster,
) -> Result<(BTreeMap<String, String>, Option<String>), ApiError> {
    let classes = match cluster.list::<StorageClass>(None).await {
        Ok(classes) => classes,
        Err(error) if error.is_refused() => return Ok((BTreeMap::new(), None)),
        Err(error) => return Err(ApiError::from(error.into_problem("the StorageClasses"))),
    };
    let default = classes
        .iter()
        .find(|c| crate::projects::storage::is_default(c))
        .and_then(|c| c.metadata.name.clone());
    let reclaim = classes
        .iter()
        .filter_map(|c| {
            c.metadata.name.clone().map(|name| {
                let policy = c.reclaim_policy.clone().unwrap_or_else(|| "Delete".into());
                (name, policy)
            })
        })
        .collect();
    Ok((reclaim, default))
}

/// The `persistentVolumeReclaimPolicy` of each bound PersistentVolume the person may read.
async fn volume_reclaim(
    cluster: &dyn Cluster,
    snapshot: &zeabur_graph::Snapshot,
) -> Result<BTreeMap<String, String>, ApiError> {
    let resource = ResourceRef::new("", "v1", "persistentvolumes", "PersistentVolume");
    let mut out = BTreeMap::new();
    for volume in snapshot
        .persistent_volume_claims
        .iter()
        .filter_map(|c| c.spec.as_ref().and_then(|s| s.volume_name.clone()))
    {
        match cluster.get_object(&resource, None, &volume).await {
            Ok(Some(found)) => {
                if let Some(policy) = read_at::<PersistentVolumeSpec>(&found.data, "/spec")?
                    .and_then(|spec| spec.persistent_volume_reclaim_policy)
                {
                    out.insert(volume, policy);
                }
            }
            Ok(None) => {}
            Err(error) if error.is_refused() || error.is_not_found() => {}
            Err(other) => {
                return Err(ApiError::from(
                    other.into_problem(&format!("PersistentVolume {volume}")),
                ));
            }
        }
    }
    Ok(out)
}

/// The person's tools pods for `project`, read with Zeabur's service account, and only when the
/// person may open a terminal in the project; none otherwise (they stop at their deadline).
async fn tools_pods(planner: &Planner<'_>, cluster: &dyn Cluster, project: &str) -> Vec<Pod> {
    let Some(zeabur) = planner.zeabur else {
        return Vec::new();
    };
    if crate::tools::Scope::Project(project.to_owned())
        .allowed(cluster)
        .await
        .is_err()
    {
        return Vec::new();
    }
    let key = plans::person_key(planner.person);
    terminal::list_pods(zeabur, &planner.settings.namespace)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|p| plans::is_tools_pod_of(p, &key, ToolsScope::Project(project)))
        .collect()
}

/// Carries out a project's deletion plan, in the order the module says.
pub(super) async fn apply(
    planner: &Planner<'_>,
    cluster: &dyn Cluster,
    project: &str,
    writes: &[ReviewedWrite],
) -> Result<Vec<Applied>, ApiError> {
    refuse_unreviewed(cluster, project, writes).await?;
    let requests: Vec<(&Target, WriteRequest)> = writes
        .iter()
        .map(|w| (&w.target, write_request(project, &w.target, &w.write)))
        .collect();
    for (target, write) in &requests {
        let dry = WriteRequest {
            dry_run: true,
            ..write.clone()
        };
        if let Err(error) = cluster.write(&dry).await {
            let problem = refused(cluster, project, target, write, error).await;
            return Err(ApiError::from(refusal(problem, writes, target, &[])));
        }
    }
    let (databases, namespace): (Vec<_>, Vec<_>) = requests
        .into_iter()
        .partition(|(target, _)| target.namespaced());
    let mut applied = Vec::new();
    for (target, write) in &databases {
        write_one(cluster, project, writes, target, write, &mut applied).await?;
    }
    let pending: Vec<&(&Target, WriteRequest)> = databases.iter().collect();
    wait_gone(cluster, project, &pending).await;
    for (target, write) in &namespace {
        write_one(cluster, project, writes, target, write, &mut applied).await?;
    }
    delete_tools_pods(planner, cluster, project).await;
    Ok(applied)
}

/// Refuses when the project has a database object the reviewed writes do not delete: one made
/// after the plan, whose loss the review did not show.
async fn refuse_unreviewed(
    cluster: &dyn Cluster,
    project: &str,
    writes: &[ReviewedWrite],
) -> Result<(), ApiError> {
    let reviewed = |database: &ProjectObject| -> Result<bool, ApiError> {
        let name = meta_of(&database.object)?.name.unwrap_or_default();
        Ok(writes.iter().any(|w| {
            let group = w.target.api_version.rsplit_once('/').map_or("", |(g, _)| g);
            group == database.resource.group
                && w.target.plural == database.resource.resource
                && w.target.name == name
        }))
    };
    let mut unreadable = Vec::new();
    let databases = databases(cluster, project, &mut unreadable).await?;
    let mut unreviewed = None;
    for database in &databases {
        if !reviewed(database)? {
            unreviewed = Some(database);
            break;
        }
    }
    let Some(database) = unreviewed else {
        return Ok(());
    };
    Err(ApiError::from(Problem::new(
        Kind::Changed,
        format!(
            "{} {} was made in project {project} after the plan, so the review does not show its loss. Plan the deletion again.",
            read_at::<String>(&database.object, "/kind")?.unwrap_or_default(),
            meta_of(&database.object)?.name.unwrap_or_default()
        ),
    )))
}

async fn write_one(
    cluster: &dyn Cluster,
    project: &str,
    writes: &[ReviewedWrite],
    target: &Target,
    write: &WriteRequest,
    applied: &mut Vec<Applied>,
) -> Result<(), ApiError> {
    match cluster.write(write).await {
        Ok(written) => {
            applied.push(Applied::of(target.clone(), written));
            Ok(())
        }
        Err(error)
            if error.is_not_found() && matches!(write.body, zeabur_kube::WriteBody::Delete(_)) =>
        {
            Ok(())
        }
        Err(error) => {
            let problem = refused(cluster, project, target, write, error).await;
            Err(ApiError::from(refusal(problem, writes, target, applied)))
        }
    }
}

/// Waits until each of `deleted` is gone, or [`DATABASE_WAIT`] has passed. A failed watch ends
/// the wait for that object.
async fn wait_gone(cluster: &dyn Cluster, project: &str, deleted: &[&(&Target, WriteRequest)]) {
    let gone = async {
        for (target, write) in deleted {
            let resource = write.target.resource();
            let mut states =
                cluster.watch_object(&resource, Some(project), &target.name, DATABASE_WAIT);
            while let Some(Ok(Some(_))) = states.next().await {}
        }
    };
    let _elapsed = tokio::time::timeout(DATABASE_WAIT, gone).await;
}

/// Deletes the person's tools pods for `project`; a pod that cannot be deleted stops at its
/// deadline.
async fn delete_tools_pods(planner: &Planner<'_>, cluster: &dyn Cluster, project: &str) {
    let Some(zeabur) = planner.zeabur else {
        return;
    };
    let namespace = planner.settings.namespace.as_str();
    for pod in tools_pods(planner, cluster, project).await {
        let name = pod.metadata.name.as_deref().unwrap_or_default();
        let write = crate::tools::delete_request(namespace, &pod);
        if let Err(error) = zeabur.write(&write).await {
            tracing::warn!(%error, pod = name, "a tools pod of a deleted project stays");
        }
    }
}

#[cfg(test)]
mod tests {
    use zeabur_modules::NotReadable;
    use zeabur_modules::databases::{Database, PROVIDERS};

    use super::*;

    fn unreadable_database() -> Database {
        let object = serde_json::from_value(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop"}
        }))
        .unwrap();
        let error = NotReadable {
            api_version: "postgresql.cnpg.io/v1".to_owned(),
            kind: "Cluster".to_owned(),
            name: "db".to_owned(),
            error: "missing field `spec`".to_owned(),
        };
        Database::unreadable(&PROVIDERS[0], "shop", &object, &error)
    }

    #[test]
    fn a_database_that_does_not_read_refuses_the_deletion_naming_it() {
        let database = unreadable_database();
        let error = refuse_unreadable(&[database]).unwrap_err();
        let text = format!("{error:?}");
        assert!(
            text.contains("db") && text.contains("missing field"),
            "{text}"
        );
    }

    #[test]
    fn a_backup_run_that_does_not_read_refuses_the_deletion() {
        let mut database = unreadable_database();
        database.errors.clear();
        database.backups.runs.push(zeabur_modules::backups::Run {
            name: "odd".to_owned(),
            provider: "cloudnative-pg".to_owned(),
            targets: Vec::new(),
            outcome: zeabur_modules::backups::Outcome::Unknown,
            started_at: None,
            finished_at: None,
            message: None,
            restore_from: None,
            object: None,
            error: Some(zeabur_model::Status::invalid_field(
                "postgresql.cnpg.io/v1",
                "Backup",
                "odd",
                "",
                &"invalid type",
            )),
        });
        let refused = refuse_unreadable(&[database]).unwrap_err();
        assert_eq!(refused.0.kind, Kind::Conflict);
    }

    #[test]
    fn a_backup_field_that_does_not_read_leaves_the_backups_unknown_and_does_not_refuse() {
        let mut database = unreadable_database();
        database.errors.clear();
        database
            .backups
            .errors
            .push(zeabur_model::Status::invalid_field(
                "postgresql.cnpg.io/v1",
                "Cluster",
                &database.name,
                "spec.plugins",
                &"invalid type",
            ));
        assert!(refuse_unreadable(std::slice::from_ref(&database)).is_ok());
        let backups = database_backups(&[database]);
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].store, BackupStore::Unknown);
    }

    #[test]
    fn readable_databases_do_not_refuse() {
        let mut database = unreadable_database();
        database.errors.clear();
        assert!(refuse_unreadable(&[database]).is_ok());
    }
}
