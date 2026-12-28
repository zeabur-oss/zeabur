//! The forms that change a running database, as the plan opens them:
//!
//! - `databaseBackups`: the keys Secret, where the backups go, the schedule, and the database
//!   edited to use them. What Zeabur set up before is edited only where the form changes it.
//! - `turnOffDatabaseBackups`: the schedule paused or the database's backups off; the keys Secret
//!   and the backups stay.
//! - `backUpDatabaseNow`: the operator's backup object, once.
//! - `removeDatabaseBackup`: the delete of a CloudNativePG `Backup`.
//! - `reshapeDatabase`: the members, their resources and their storage.
//! - `addPerThreadCaches`: `GLIBC_TUNABLES` for a MongoDB 8 of the Percona Operator.
//!
//! Each reads the database as the person.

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
use kube::Resource;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{Secret, ServiceAccount};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::kernel::names::LABEL_DATABASE;
use zeabur_modules::database_backups::{
    KeysSecret, Names, Target, Time, check_target, current_target, own_backups, own_schedule,
    region_entry, region_in_secret, secret_keys,
};
use zeabur_modules::databases::{Database, Engine, Store, check_storage};
use zeabur_modules::merge_patch::{Json as Value, Object, diff, object, spec_of};
use zeabur_modules::{cloudnative_pg, dragonfly, mariadb_operator, moco, percona_mongodb};
use zeabur_plan::{Change, CopyS3KeysChange, DataEdit, DataKind, Draft, ResourceRef};

use super::databases::read_found;
use super::volume_backups::{BackupKeys, backup_name, created, internal, missing, refused};
use crate::error::{ApiError, Problems, get_read, read_problem};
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
        return Err(refused(format!(
            "Zeabur does not manage database {name}; edit its YAML instead."
        )));
    }
    if let Some(status) = database.unread() {
        return Err(refused(format!(
            "Zeabur could not read database {name}, so it does not change it: {}",
            status.message
        )));
    }
    Ok((database, backups_error))
}

pub(super) fn unread(status: Status) -> ApiError {
    ApiError::from(Problem::new(
        Kind::from_status(&status.reason, status.code),
        status.message,
    ))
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

/// The database, refused when its backups did not read or its engine has none.
async fn find_backed_up(
    cluster: &dyn Cluster,
    project: &str,
    engine: Engine,
    name: &str,
) -> Result<Database, ApiError> {
    let (database, error) = find_with_backups(cluster, project, engine, name).await?;
    if let Some(status) = error {
        return Err(unread(status));
    }
    if !database.backups.errors.is_empty() {
        return Err(refused(format!(
            "Zeabur could not read the backups of database {name}, so it does not change them."
        )));
    }
    if database.engine == Engine::Dragonfly {
        return Err(refused(format!(
            "Database {name} snapshots to its own volume; Zeabur does not back it up."
        )));
    }
    Ok(database)
}

fn resource_of(database: &Database) -> ResourceRef {
    ResourceRef {
        group: database.api_group.clone(),
        version: database.api_group_version.clone(),
        resource: database.resource.clone(),
    }
}

/// `object` with the label of the database `database`.
pub(super) fn labelled<K: Resource>(mut object: K, database: &str) -> K {
    object
        .meta_mut()
        .labels
        .get_or_insert_default()
        .insert(LABEL_DATABASE.to_owned(), database.to_owned());
    object
}

/// An edit that merges `spec` into the spec of the object `name`; none when `spec` is empty.
fn spec_edit(
    resource: ResourceRef,
    kind: &str,
    name: &str,
    spec: Object,
) -> Result<Option<Change>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Copy<'a> {
        api_version: String,
        kind: &'a str,
        metadata: Named<'a>,
        spec: Object,
    }
    #[derive(Serialize)]
    struct Named<'a> {
        name: &'a str,
    }
    if spec.is_empty() {
        return Ok(None);
    }
    let yaml = serde_json::to_string(&Copy {
        api_version: resource.api_version(),
        kind,
        metadata: Named { name },
        spec,
    })
    .map_err(|e| internal(kind, &e))?;
    Ok(Some(Change::Edit {
        resource,
        name: name.to_owned(),
        yaml,
        base: None,
        spec_only: true,
    }))
}

/// The database's object edited by `change`, read as `T`, if that changes it: a merge patch with
/// a null for each field `change` removes.
fn edit_object<T>(
    database: &Database,
    change: impl FnOnce(&mut T) -> Result<(), serde_json::Error>,
) -> Result<Option<Change>, ApiError>
where
    T: Serialize + DeserializeOwned + Default + Clone,
{
    let what = &database.kind;
    let before: T = spec_of(&database.object).map_err(|e| internal(what, &e))?;
    let mut after = before.clone();
    change(&mut after).map_err(|e| internal(what, &e))?;
    let patch = diff(
        &object(&after).map_err(|e| internal(what, &e))?,
        &object(&before).map_err(|e| internal(what, &e))?,
    );
    spec_edit(resource_of(database), what, &database.name, patch)
}

#[derive(Deserialize)]
struct SpecOf {
    #[serde(default)]
    spec: Object,
}

/// `after` created with the database's label, or, when the object exists as the form last wrote
/// it, `before`, edited where the form changes it.
fn write<K>(database: &Database, after: K, before: Option<&K>) -> Result<Option<Change>, ApiError>
where
    K: Resource<DynamicType = ()> + Serialize,
{
    if before.is_none() {
        return write_object(&labelled(after, &database.name), None);
    }
    write_object(&after, before)
}

/// `after` created, or, when the object exists as `before`, its spec edited where they differ.
pub(super) fn write_object<K>(after: &K, before: Option<&K>) -> Result<Option<Change>, ApiError>
where
    K: Resource<DynamicType = ()> + Serialize,
{
    let kind = K::kind(&());
    let Some(before) = before else {
        return created(after, &kind).map(Some);
    };
    let spec = |written: &K| {
        object(written)
            .and_then(|o| serde_json::from_value::<SpecOf>(o.into()))
            .map(|o| o.spec)
            .map_err(|e| internal(&kind, &e))
    };
    let resource = ResourceRef {
        group: K::group(&()).into_owned(),
        version: K::version(&()).into_owned(),
        resource: K::plural(&()).into_owned(),
    };
    let name = after.meta().name.clone().unwrap_or_default();
    spec_edit(resource, &kind, &name, diff(&spec(after)?, &spec(before)?))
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

/// The keys Secret's writes: none when it stays, else typed keys, or the keys of a destination.
/// Where the Secret holds the region, an empty region keeps the one it has.
fn key_writes(
    database: &Database,
    target: &Target,
    keys: KeysSecret,
) -> Result<Vec<Change>, ApiError> {
    let Some(names) = secret_keys(database.engine) else {
        return Ok(Vec::new());
    };
    let name = Names::of(&database.name).secret;
    let more = region_entry(database, target, keys);
    if !keys.exist || target.destination.is_some() {
        let typed = match target.destination {
            Some(_) => Vec::new(),
            None => vec![
                (
                    names.access_key_id.to_owned(),
                    target.access_key.trim().to_owned(),
                ),
                (
                    names.secret_access_key.to_owned(),
                    target.secret_key.trim().to_owned(),
                ),
            ],
        };
        let secret = labelled(
            Secret {
                metadata: ObjectMeta {
                    name: Some(name),
                    ..ObjectMeta::default()
                },
                type_: Some("Opaque".to_owned()),
                string_data: Some(typed.into_iter().chain(more).collect()),
                ..Secret::default()
            },
            &database.name,
        );
        return Ok(vec![match &target.destination {
            None => created(&secret, "Secret")?,
            Some(destination) => Change::CopyS3Keys(CopyS3KeysChange {
                destination: destination.clone(),
                object: serde_json::to_value(&secret).map_err(|e| internal("Secret", &e))?,
                access_key_id: names.access_key_id.to_owned(),
                secret_access_key: names.secret_access_key.to_owned(),
                generate: BTreeMap::new(),
            }),
        }]);
    }
    let typed = if target.keeps_keys(keys.exist) {
        Vec::new()
    } else {
        vec![
            (
                names.access_key_id.to_owned(),
                target.access_key.trim().to_owned(),
            ),
            (
                names.secret_access_key.to_owned(),
                target.secret_key.trim().to_owned(),
            ),
        ]
    };
    let more = if region_in_secret(database.engine) {
        more
    } else {
        Vec::new()
    };
    let changes: Vec<DataEdit> = typed
        .into_iter()
        .chain(more)
        .map(|(key, value)| DataEdit {
            op: "set".to_owned(),
            key,
            value: Some(value),
        })
        .collect();
    Ok(if changes.is_empty() {
        Vec::new()
    } else {
        vec![Change::Data {
            resource_version: None,
            kind: DataKind::Secret,
            name,
            changes,
        }]
    })
}

/// Pause the other schedules before changing the shared keys or starting the next one.
fn pause_mariadb(database: &Database, keep: Option<&str>) -> Result<Vec<Change>, ApiError> {
    use mariadb_operator::crd::Backup;
    let names = Names::of(&database.name);
    let mut changes = Vec::new();
    for (name, spec) in &database.backups.mariadb {
        let Some(schedule) = &spec.schedule else {
            continue;
        };
        if keep == Some(name.as_str()) || schedule.suspend == Some(true) {
            continue;
        }
        if !mariadb_operator::writes::own_schedule(&names, name, spec) {
            return Err(refused(format!(
                "Database {} already has a backup schedule named {name} outside Zeabur.",
                database.name
            )));
        }
        let before = Backup::new(name, spec.clone());
        let mut after = before.clone();
        if let Some(schedule) = &mut after.spec.schedule {
            schedule.suspend = Some(true);
        }
        changes.extend(write_object(&after, Some(&before))?);
    }
    Ok(changes)
}

fn mariadb_backups(
    database: &Database,
    target: &Target,
    keys: KeysSecret,
) -> Result<Vec<Change>, ApiError> {
    let name = database.name.as_str();
    let schedules = &database.backups.mariadb;
    let backup =
        mariadb_operator::writes::scheduled_backup(name, &database.object, target, schedules);
    let next = backup.metadata.name.as_deref().unwrap_or_default();
    let before = schedules
        .get(next)
        .map(|spec| mariadb_operator::crd::Backup::new(next, spec.clone()));
    if before
        .as_ref()
        .is_some_and(|b| b.spec.storage != backup.spec.storage || b.spec.schedule.is_none())
    {
        return Err(refused(format!(
            "Backup {next} already exists at a different location."
        )));
    }
    let mut changes = pause_mariadb(database, Some(next))?;
    changes.extend(key_writes(database, target, keys)?);
    changes.extend(write(database, backup, before.as_ref())?);
    Ok(changes)
}

fn paused(database: &Database) -> bool {
    own_schedule(database).is_some_and(|s| s.paused)
}

fn mysql_backups(
    database: &Database,
    target: &Target,
    current: Option<&Target>,
    keys: KeysSecret,
) -> Result<Vec<Change>, ApiError> {
    let name = database.name.as_str();
    let names = Names::of(name);
    let mut changes = Vec::new();
    if current.is_none() {
        let account = ServiceAccount {
            metadata: ObjectMeta {
                name: Some(names.account.clone()),
                ..ObjectMeta::default()
            },
            ..ServiceAccount::default()
        };
        changes.push(created(&labelled(account, name), "ServiceAccount")?);
    }
    changes.extend(key_writes(database, target, keys)?);
    let policy = |target: &Target| {
        moco::writes::policy(
            name,
            database.storage.as_deref(),
            database.storage_class.as_deref(),
            target,
        )
    };
    changes.extend(write(
        database,
        policy(target),
        current
            .map(|c| {
                let mut before = policy(c);
                before.spec.time_zone = own_schedule(database).and_then(|s| s.time_zone.clone());
                before
            })
            .as_ref(),
    )?);
    changes.extend(edit_object(
        database,
        |spec: &mut moco::writes::ClusterEdit| {
            spec.backup_policy_name = Some(names.store.clone());
            Ok(())
        },
    )?);

    Ok(changes)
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
    let database = find_backed_up(cluster, project, engine, &name).await?;
    let keys = keys_of(cluster, project, &database).await?;
    let target = target_of(&form);
    check_target(&target, keys).map_err(refused)?;
    let current = own_backups(&database).then(|| current_target(&database));
    let name = database.name.as_str();
    let names = Names::of(name);
    let mut changes = Vec::new();
    match database.engine {
        Engine::Postgresql => {
            changes.extend(key_writes(&database, &target, keys)?);
            // The ObjectStore names the region only when the Secret will hold it.
            let region = keys.region_saved || !region_entry(&database, &target, keys).is_empty();
            changes.extend(write(
                &database,
                cloudnative_pg::writes::object_store(name, &target, region),
                current
                    .as_ref()
                    .map(|c| cloudnative_pg::writes::object_store(name, c, keys.region_saved))
                    .as_ref(),
            )?);
            changes.extend(edit_object(&database, |spec| {
                cloudnative_pg::writes::with_plugin(spec, Some(&names.store));
                Ok(())
            })?);
            let scheduled = current
                .as_ref()
                .filter(|_| own_schedule(&database).is_some())
                .map(|c| {
                    let mut now =
                        cloudnative_pg::writes::scheduled_backup(name, c, paused(&database));
                    // It may not say where its backups go, so every save writes the whole place.
                    now.spec.plugin_configuration = None;
                    now
                });
            changes.extend(write(
                &database,
                cloudnative_pg::writes::scheduled_backup(name, &target, false),
                scheduled.as_ref(),
            )?);
        }
        Engine::Mongodb => {
            changes.extend(key_writes(&database, &target, keys)?);
            changes.extend(edit_object(&database, |spec| {
                percona_mongodb::writes::with_backups(spec, name, &target, current.as_ref())
            })?);
        }
        Engine::Mysql => changes.extend(mysql_backups(&database, &target, current.as_ref(), keys)?),
        Engine::Mariadb => changes.extend(mariadb_backups(&database, &target, keys)?),
        Engine::Dragonfly => {}
    }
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
    let database = find_backed_up(cluster.as_ref(), &project, engine, &name).await?;
    let name = name.as_str();
    let current = current_target(&database);
    let mut changes = Vec::new();
    match database.engine {
        Engine::Postgresql => {
            changes.extend(edit_object(&database, |spec| {
                cloudnative_pg::writes::with_plugin(spec, None);
                Ok(())
            })?);
            if own_schedule(&database).is_some() {
                let schedule =
                    |suspend| cloudnative_pg::writes::scheduled_backup(name, &current, suspend);
                changes.extend(write(
                    &database,
                    schedule(true),
                    Some(&schedule(paused(&database))),
                )?);
            }
        }
        Engine::Mongodb => changes.extend(edit_object(&database, |spec| {
            percona_mongodb::writes::without_backups(spec);
            Ok(())
        })?),
        Engine::Mysql => {
            changes.extend(edit_object(
                &database,
                |spec: &mut moco::writes::ClusterEdit| {
                    spec.backup_policy_name = None;
                    Ok(())
                },
            )?);
        }
        Engine::Mariadb => changes.extend(pause_mariadb(&database, None)?),
        Engine::Dragonfly => {}
    }
    Ok(Json(Draft::of(changes)))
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
    let database = find_backed_up(cluster.as_ref(), &project, engine, &name).await?;
    let name = name.as_str();
    let backup = backup_name(name, (state.clock)());
    let store = database.backups.store.as_ref();
    let change = match database.engine {
        Engine::Postgresql => created(
            &labelled(
                cloudnative_pg::writes::backup(
                    name,
                    &backup,
                    store.and_then(Store::location).as_ref(),
                ),
                name,
            ),
            "Backup",
        ),
        Engine::Mariadb => created(
            &labelled(
                mariadb_operator::writes::backup(
                    name,
                    &database.object,
                    database.backups.mariadb_s3(),
                    &backup,
                ),
                name,
            ),
            "Backup",
        ),
        Engine::Mongodb => {
            if !database.backups.ready {
                return Err(refused(format!(
                    "Wait for database {name} to restart with backups before backing it up."
                )));
            }
            let storage = store.map_or("backups", |s| s.name.as_str());
            created(
                &labelled(
                    percona_mongodb::writes::backup(name, storage, &backup),
                    name,
                ),
                "PerconaServerMongoDBBackup",
            )
        }
        Engine::Mysql | Engine::Dragonfly => Err(refused(format!(
            "Database {name} backs up only on its schedule."
        ))),
    }?;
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
    let database = find_backed_up(cluster.as_ref(), &project, engine, &name).await?;
    if database.engine != Engine::Postgresql {
        return Err(refused(format!(
            "Only a PostgreSQL backup record is removed this way; database {name} is not PostgreSQL."
        )));
    }
    if !database.backups.runs.iter().any(|run| run.name == backup) {
        return Err(missing(
            &project,
            &format!("backup {backup} of database {name}"),
        ));
    }
    Ok(Json(Draft::of(vec![Change::Delete {
        resource: ResourceRef {
            group: "postgresql.cnpg.io".to_owned(),
            version: "v1".to_owned(),
            resource: "backups".to_owned(),
        },
        name: backup,
        resource_version: None,
        uid: None,
        owned: false,
        with: None,
    }])))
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
        return Err(refused("A database has at least one member.".to_owned()));
    }
    let storage = form.storage.trim();
    check_storage(database.storage.as_deref(), storage).map_err(refused)?;
    let resources: Option<Value> = form
        .resources
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| internal("resources", &e))?;
    let members = form.members;
    let edit = match database.engine {
        Engine::Postgresql => edit_object(&database, |spec| {
            cloudnative_pg::writes::reshape(spec, members, resources, storage);
            Ok(())
        }),
        Engine::Mongodb => edit_object(&database, |spec| {
            percona_mongodb::writes::reshape(
                spec,
                members,
                resources,
                storage,
                database.storage.as_deref(),
            );
            Ok(())
        }),
        Engine::Mysql => edit_object(&database, |spec| {
            moco::writes::reshape(spec, members, resources, storage);
            Ok(())
        }),
        Engine::Mariadb => edit_object(&database, |spec| {
            mariadb_operator::writes::reshape(spec, members, resources, storage);
            Ok(())
        }),
        Engine::Dragonfly => {
            let limit = |key: &str| {
                form.resources
                    .as_ref()
                    .and_then(|r| r.limits.get(key))
                    .map(String::as_str)
            };
            edit_object(&database, |spec| {
                dragonfly::writes::reshape(
                    spec,
                    members,
                    resources.map(|r| (r, limit("cpu"), limit("memory"))),
                );
                Ok(())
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
        refused(format!(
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
        Engine::Mysql => edit_object(&database, |spec: &mut moco::writes::ClusterEdit| {
            if let Some(server) = spec
                .pod_template
                .as_mut()
                .and_then(|p| p.spec.as_mut())
                .and_then(|s| s.containers.as_mut())
                .and_then(|cs| cs.iter_mut().find(|c| c.name.as_deref() == Some("mysqld")))
            {
                server.image = Some(patch.image.clone());
            }
            Ok(())
        }),
        Engine::Mariadb => edit_object(
            &database,
            |spec: &mut mariadb_operator::writes::ClusterEdit| {
                spec.image = Some(patch.image.clone());
                Ok(())
            },
        ),
        Engine::Mongodb => edit_object(
            &database,
            |spec: &mut percona_mongodb::writes::ClusterEdit| {
                spec.image = Some(patch.image.clone().into());
                Ok(())
            },
        ),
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
        return Err(refused(format!(
            "The operator of database {name} has no automatic updates."
        )));
    }
    let apply = percona_mongodb::writes::updates(form.enabled, database.version.as_deref())
        .ok_or_else(|| {
            refused(format!(
                "The version of database {name} is unknown, so its automatic updates cannot be turned on."
            ))
        })?;
    let edit = edit_object(&database, |spec| {
        percona_mongodb::writes::automatic_updates(spec, apply);
        Ok(())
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
        return Err(refused(format!(
            "Database {name} is not a MongoDB of the Percona Operator."
        )));
    }
    let database = find(cluster.as_ref(), &project, engine, &name).await?;
    let version = database.version.as_deref().or(database.image.as_deref());
    let edit = edit_object(&database, |spec| {
        percona_mongodb::writes::per_thread_caches(spec, version);
        Ok(())
    })?;
    Ok(Json(Draft::of(edit.into_iter().collect())))
}
