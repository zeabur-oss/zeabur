//! The changes to a running database, each built from what the person asks for and read as the
//! person. Nothing is written: the web plans the changes of the [`Draft`].
//!
//! - `POST …/databases/{engine}/{name}/backups/plan`: the keys Secret, where the backups go, the
//!   schedule, and the database edited to use them. What Zeabur set up before is edited only where
//!   the form changes it.
//! - `POST …/backups/stop/plan`: the schedule paused or the database's backups off; the keys Secret
//!   and the backups stay.
//! - `POST …/backups/now/plan`: the operator's backup object, once.
//! - `POST …/backups/{backup}/remove/plan`: the delete of a CloudNativePG `Backup`.
//! - `POST …/update/plan`: a newer patch release of the same line from the catalog.
//! - `POST …/shape/plan`: the members, their resources and their storage.
//! - `POST …/per-thread-caches/plan`: `GLIBC_TUNABLES` for a MongoDB 8 of the Percona Operator.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_modules::database_backups::{
    BackupChanges, KeysSecret, Names, Target, Time, check_target, current_target, own_backups,
    secret_keys,
};
use zeabur_modules::databases::{Database, DatabaseProvider, Engine, check_storage};
use zeabur_modules::merge_patch::Json as Value;
use zeabur_modules::{cloudnative_pg, dragonfly, mariadb_operator, moco, percona_mongodb};
use zeabur_plan::{Change, Draft, ResourceRef};

use super::backups::{BackupKeys, backup_name};
use super::databases::read_found;
use crate::error::{
    ApiError, Problems, get_read, invalid, missing, read_problem, unread, unwritten,
};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// Backups of a database to an S3 bucket, on a schedule.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseBackupsForm {
    /// The bucket's endpoint: an `http` or `https` URL.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The folder in the bucket; the database's name when empty. MySQL ignores it: MOCO writes to
    /// `moco/<namespace>/<name>`.
    #[serde(default)]
    pub path: String,
    /// The bucket's region; `us-east-1` when empty, or the region the keys Secret holds.
    #[serde(default)]
    pub region: String,
    /// The bucket's keys; absent keeps the keys of the database's keys Secret.
    #[serde(default)]
    pub keys: Option<BackupKeys>,
    /// When the backups run.
    pub time: Time,
    /// How many days of backups to keep.
    #[schema(minimum = 1, maximum = 365)]
    pub keep_days: u32,
}

/// The members of a database, what each asks for, and its storage.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseShapeForm {
    /// How many members it runs.
    #[schema(minimum = 1)]
    pub members: i64,
    /// What each member asks for and may use; absent leaves it as it is.
    #[serde(default)]
    pub resources: Option<MemberResources>,
    /// Each member's storage, a quantity such as `10Gi`; it only grows. Dragonfly keeps its own.
    pub storage: String,
}

/// A member's CPU and memory, by resource (`cpu`, `memory`); one left out is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MemberResources {
    /// What each member reserves.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requests: BTreeMap<String, String>,
    /// The most each member may use.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits: BTreeMap<String, String>,
}

/// The database `name` of `engine` in `project`, with its backups, read as the person, and why
/// what its backups are read from did not read.
///
/// Refused when Zeabur does not manage it, or its object does not read: a form filled from the
/// empty rest would overwrite what the object says.
pub(super) async fn find_with_backups(
    cluster: &dyn Cluster,
    project: &str,
    engine: Engine,
    name: &str,
) -> Result<(Database, Option<Status>), ApiError> {
    let found = read_found(cluster, &[], project, |p| {
        p.engine == engine && !p.unmanaged
    })
    .await
    .map_err(|e| ApiError::from(e.into_problem(&format!("databases of {project}"))))?;
    let mut backups_error = None;
    for operator in found.operators {
        if let Some(status) = operator.error {
            return Err(unread(status));
        }
        backups_error = backups_error.or(operator.backups_error);
    }
    let database = found
        .items
        .into_iter()
        .find(|d| d.name == name)
        .ok_or_else(|| missing(project, &format!("database {name}")))?;
    if database.unmanaged {
        return Err(invalid(format!(
            "Zeabur does not manage database {name}; edit its YAML instead."
        )));
    }
    if let Some(status) = database.unread() {
        return Err(invalid(format!(
            "Zeabur could not read database {name}, so it does not change it: {}",
            status.message
        )));
    }
    Ok((database, backups_error))
}

/// The database `name` of `engine` in `project`, as [`find_with_backups`] reads it.
async fn find(
    cluster: &dyn Cluster,
    project: &str,
    engine: Engine,
    name: &str,
) -> Result<Database, ApiError> {
    let (database, _) = find_with_backups(cluster, project, engine, name).await?;
    Ok(database)
}

/// The database and the changes to its backups, refused when they did not read or Zeabur does not
/// back it up.
async fn find_backed_up(
    cluster: &dyn Cluster,
    project: &str,
    engine: Engine,
    name: &str,
) -> Result<(Database, &'static BackupChanges), ApiError> {
    let (database, error) = find_with_backups(cluster, project, engine, name).await?;
    if let Some(status) = error {
        return Err(unread(status));
    }
    if !database.backups.errors.is_empty() {
        return Err(invalid(format!(
            "Zeabur could not read the backups of database {name}, so it does not change them."
        )));
    }
    let backups = DatabaseProvider::managed(engine)
        .and_then(|p| p.backups.as_ref())
        .ok_or_else(|| {
            invalid(format!(
                "Database {name} snapshots to its own volume; Zeabur does not back it up."
            ))
        })?;
    Ok((database, backups))
}

/// The keys Secret, read as the person. A Secret the person may not read is taken to exist and
/// to hold the region, as Zeabur writes it.
async fn keys_of(
    cluster: &dyn Cluster,
    project: &str,
    database: &Database,
) -> Result<KeysSecret, ApiError> {
    let name = Names::of(&database.name).secret;
    let region = secret_keys(database.engine).and_then(|k| k.region);
    match cluster.find::<Secret>(Some(project), &name).await {
        Ok(Some(secret)) => Ok(KeysSecret {
            exist: true,
            region_saved: region.is_some_and(|key| {
                secret.data.is_some_and(|d| d.contains_key(key))
                    || secret.string_data.is_some_and(|d| d.contains_key(key))
            }),
        }),
        Ok(None) => Ok(KeysSecret {
            exist: false,
            region_saved: false,
        }),
        Err(e) if e.is_refused() => Ok(KeysSecret {
            exist: true,
            region_saved: true,
        }),
        Err(e) => Err(read_problem(
            e,
            &format!("Secret {name}"),
            get_read("", "secrets", Some(project), &name),
        )),
    }
}

/// The form as a target.
fn target_of(form: &DatabaseBackupsForm) -> Target {
    let (access_key, secret_key, destination) = match &form.keys {
        None => (String::new(), String::new(), None),
        Some(BackupKeys::Typed {
            access_key,
            secret_key,
        }) => (access_key.clone(), secret_key.clone(), None),
        Some(BackupKeys::Destination { name }) => {
            (String::new(), String::new(), Some(name.clone()))
        }
    };
    Target {
        endpoint: form.endpoint.clone(),
        bucket: form.bucket.clone(),
        path: form.path.clone(),
        region: form.region.clone(),
        access_key,
        secret_key,
        destination,
        time: form.time,
        keep_days: form.keep_days,
    }
}

/// The changes that back the database of `form` up as it says, read as the person: the keys
/// Secret, where the backups go, the schedule, and the database edited to use them.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/backups/plan", tag = "projects",
    operation_id = "planDatabaseBackups",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database")),
    request_body = DatabaseBackupsForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn backups(
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
    Json(form): Json<DatabaseBackupsForm>,
) -> Result<Json<Draft>, ApiError> {
    let cluster = cluster.as_ref();
    let project = project.as_str();
    let (database, backups) = find_backed_up(cluster, project, engine, &name).await?;
    let keys = keys_of(cluster, project, &database).await?;
    let target = target_of(&form);
    check_target(&target, keys).map_err(invalid)?;
    let current = own_backups(&database).then(|| current_target(&database));
    let changes = (backups.set_up)(&database, &target, current.as_ref(), keys)?;
    Ok(Json(Draft::of(changes)))
}

/// The changes that turn the database's backups off, read as the person. Where the operator can
/// pause, the schedule pauses: CloudNativePG's plugin entry is disabled and its schedule paused,
/// MariaDB's schedule paused. MongoDB keeps its storage and tasks for turning backups on again.
/// MOCO deletes the backup CronJob once the cluster names no policy; the policy stays.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/backups/stop/plan", tag = "projects",
    operation_id = "planStopDatabaseBackups",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn stop(
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
) -> Result<Json<Draft>, ApiError> {
    let (database, backups) = find_backed_up(cluster.as_ref(), &project, engine, &name).await?;
    Ok(Json(Draft::of((backups.stop)(&database)?)))
}

/// The change that backs the database up once now, to where its backups go, read as the person.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/backups/now/plan", tag = "projects",
    operation_id = "planDatabaseBackupNow",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn now(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
) -> Result<Json<Draft>, ApiError> {
    let (database, backups) = find_backed_up(cluster.as_ref(), &project, engine, &name).await?;
    let now = backups
        .now
        .ok_or_else(|| invalid(format!("Database {name} backs up only on its schedule.")))?;
    let change = now(&database, &backup_name(&name, (state.clock)()))?;
    Ok(Json(Draft::of(vec![change])))
}

/// The delete of the CloudNativePG `Backup` `backup` of the database, which frees it for the next
/// backup.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/backups/{backup}/remove/plan", tag = "projects",
    operation_id = "planRemoveDatabaseBackup",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database"),
           ("backup" = String, Path, description = "The backup")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn remove(
    Person(cluster): Person,
    Path((project, engine, name, backup)): Path<(String, Engine, String, String)>,
) -> Result<Json<Draft>, ApiError> {
    let (database, backups) = find_backed_up(cluster.as_ref(), &project, engine, &name).await?;
    let record = backups.record.ok_or_else(|| {
        invalid(format!(
            "Only a PostgreSQL backup record is removed this way; database {name} is not PostgreSQL."
        ))
    })?;
    if !database.backups.runs.iter().any(|run| run.name == backup) {
        return Err(missing(
            &project,
            &format!("backup {backup} of database {name}"),
        ));
    }
    let resource = ResourceRef {
        group: record.group.to_owned(),
        version: record.version.to_owned(),
        resource: record.resource.to_owned(),
    };
    Ok(Json(Draft::of(vec![Change::delete(resource, backup)])))
}

/// The edit that gives the database of `form` its members, their resources and storage, read as
/// the person. A Dragonfly's storage stays: the operator keeps its claim template.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/shape/plan", tag = "projects",
    operation_id = "planDatabaseShape",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database")),
    request_body = DatabaseShapeForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn shape(
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
    Json(form): Json<DatabaseShapeForm>,
) -> Result<Json<Draft>, ApiError> {
    let database = find(cluster.as_ref(), &project, engine, &name).await?;
    if form.members < 1 {
        return Err(invalid("A database has at least one member.".to_owned()));
    }
    let storage = form.storage.trim();
    check_storage(database.storage.as_deref(), storage).map_err(invalid)?;
    let resources: Option<Value> = form
        .resources
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| unwritten("resources", &e))?;
    let members = form.members;
    let edit = match database.engine {
        Engine::Postgresql => database.edit(|spec| {
            cloudnative_pg::writes::reshape(spec, members, resources, storage);
        }),
        Engine::Mongodb => database.edit(|spec| {
            percona_mongodb::writes::reshape(
                spec,
                members,
                resources,
                storage,
                database.storage.as_deref(),
            );
        }),
        Engine::Mysql => database.edit(|spec| {
            moco::writes::reshape(spec, members, resources, storage);
        }),
        Engine::Mariadb => database.edit(|spec| {
            mariadb_operator::writes::reshape(spec, members, resources, storage);
        }),
        Engine::Dragonfly => {
            let limit = |key: &str| {
                form.resources
                    .as_ref()
                    .and_then(|r| r.limits.get(key))
                    .map(String::as_str)
            };
            database.edit(|spec| {
                dragonfly::writes::reshape(
                    spec,
                    members,
                    resources.map(|r| (r, limit("cpu"), limit("memory"))),
                );
            })
        }
    }?;
    Ok(Json(Draft::of(edit.into_iter().collect())))
}

/// The version the person saw in settings.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DatabaseUpdateForm {
    /// The requested patch version.
    pub version: String,
}

/// Change only the database server image to the catalog's patch release.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/update/plan", tag = "projects",
    operation_id = "planDatabaseUpdate",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`mysql`, `mariadb` or `mongodb`"),
           ("name" = String, Path, description = "The database")),
    request_body = DatabaseUpdateForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn update(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
    Json(form): Json<DatabaseUpdateForm>,
) -> Result<Json<Draft>, ApiError> {
    let database = find(cluster.as_ref(), &project, engine, &name).await?;
    let catalog = crate::cluster::catalog::current(&state).await;
    let unavailable = || {
        invalid(format!(
            "Version {} is not available for {name}. Reload the database settings.",
            form.version
        ))
    };
    let patch = catalog
        .database_patches
        .get(&engine)
        .filter(|p| p.version == form.version && p.updates(&database))
        .ok_or_else(unavailable)?;
    let edit = match engine {
        Engine::Mysql => database.edit(|spec: &mut moco::writes::ClusterEdit| {
            if let Some(server) = spec
                .pod_template
                .as_mut()
                .and_then(|p| p.spec.as_mut())
                .and_then(|s| s.containers.as_mut())
                .and_then(|cs| cs.iter_mut().find(|c| c.name.as_deref() == Some("mysqld")))
            {
                server.image = Some(patch.image.clone());
            }
        }),
        Engine::Mariadb => database.edit(|spec: &mut mariadb_operator::writes::ClusterEdit| {
            spec.image = Some(patch.image.clone());
        }),
        Engine::Mongodb => database.edit(|spec: &mut percona_mongodb::writes::ClusterEdit| {
            spec.image = Some(patch.image.clone().into());
        }),
        Engine::Postgresql | Engine::Dragonfly => return Err(unavailable()),
    }?
    .ok_or_else(unavailable)?;
    Ok(Json(Draft::of(vec![edit])))
}

/// Whether the operator updates the database on its own.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AutomaticUpdatesForm {
    /// On or off.
    pub enabled: bool,
}

/// The edit that turns a MongoDB's automatic updates on or off, read as the person. When on, they
/// stay on its release line.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/automatic-updates/plan", tag = "projects",
    operation_id = "planAutomaticUpdates",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`mongodb`"),
           ("name" = String, Path, description = "The database")),
    request_body = AutomaticUpdatesForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn automatic_updates(
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
    Json(form): Json<AutomaticUpdatesForm>,
) -> Result<Json<Draft>, ApiError> {
    let database = find(cluster.as_ref(), &project, engine, &name).await?;
    if database.automatic_updates.is_none() {
        return Err(invalid(format!(
            "The operator of database {name} has no automatic updates."
        )));
    }
    let apply = percona_mongodb::writes::updates(form.enabled, database.version.as_deref())
        .ok_or_else(|| {
            invalid(format!(
                "The version of database {name} is unknown, so its automatic updates cannot be turned on."
            ))
        })?;
    let edit = database.edit(|spec| {
        percona_mongodb::writes::automatic_updates(spec, apply);
    })?;
    Ok(Json(Draft::of(edit.into_iter().collect())))
}

/// The edit that gives each replica set of a MongoDB 8 per-thread caches, read as the person;
/// none for an earlier MongoDB or one that has them.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/per-thread-caches/plan", tag = "projects",
    operation_id = "planPerThreadCaches",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn per_thread_caches(
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
) -> Result<Json<Draft>, ApiError> {
    if engine != Engine::Mongodb {
        return Err(invalid(format!(
            "Database {name} is not a MongoDB of the Percona Operator."
        )));
    }
    let database = find(cluster.as_ref(), &project, engine, &name).await?;
    let version = database.version.as_deref().or(database.image.as_deref());
    let edit = database.edit(|spec| {
        percona_mongodb::writes::per_thread_caches(spec, version);
    })?;
    Ok(Json(Draft::of(edit.into_iter().collect())))
}
