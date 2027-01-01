//! What Zeabur writes for a `PerconaServerMongoDB`: its backups in its own spec, a backup now,
//! its shape, and per-thread caches for MongoDB 8.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use zeabur_plan::Change;

use super::crd::{
    BackupSource, BackupSpec, PerconaServerMongoDBBackup, PerconaServerMongoDBRestore, RestoreSpec,
    Retention, S3, Storage, Task,
};
use crate::backups::Recorded;
use crate::changes::{Changes, Edit, NoChange, created};
use crate::database_backups::{KeysSecret, Names, Target, key_changes};
use crate::database_restore::{Copy, KeptSecret, Start, database, made_for, own_account};
use crate::databases::{Database, labelled};
use crate::merge_patch::{ClaimEdit, Json, Object, object, patched, spec_of};

/// The image of the backup agents when the cluster names none.
const PBM_IMAGE: &str = "percona/percona-backup-mongodb:2.15.0";

/// The storage and the task Zeabur writes.
const STORAGE: &str = "backups";
const TASK: &str = "scheduled";

/// The fields of a `PerconaServerMongoDB`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEdit {
    /// The image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<Json>,
    /// The replica sets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replsets: Option<Vec<ReplsetEdit>>,
    /// The backups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<BackupEdit>,
    /// Which releases the operator moves the cluster to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_options: Option<UpgradeOptionsEdit>,
    /// The Secrets the operator reads and writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<SecretsEdit>,
    /// Whether the operator grows the volumes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_volume_expansion: Option<bool>,
    /// What the operator allows that it would refuse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsafe_flags: Option<Object>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The automatic updates' fields Zeabur edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeOptionsEdit {
    /// The release of Percona's version service, or `disabled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply: Option<Json>,
    /// When the operator asks for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Json>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The Secrets of a cluster.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretsEdit {
    /// The system users and their passwords.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<String>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A replica set's fields Zeabur edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplsetEdit {
    /// How many members it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    /// What each member asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Json>,
    /// Each member's volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_spec: Option<VolumeSpecEdit>,
    /// The ServiceAccount its Pods run as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_account_name: Option<String>,
    /// The variables of `mongod`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Vec<EnvEdit>>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A replica set's volume.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeSpecEdit {
    /// The claim of each member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistent_volume_claim: Option<ClaimEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A variable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvEdit {
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Json>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The backups' fields Zeabur edits; the storages and tasks are kept as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEdit {
    /// Whether the backup agents run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The agents' image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<Json>,
    /// Where backups go, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storages: Option<Object>,
    /// The scheduled backups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tasks: Option<Vec<Json>>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// What the form reads of a task.
#[derive(Debug, Default, Deserialize)]
struct TaskView {
    #[serde(default)]
    name: Option<Json>,
    #[serde(default)]
    schedule: Option<Json>,
    #[serde(default)]
    retention: Option<RetentionView>,
}

#[derive(Debug, Default, Deserialize)]
struct RetentionView {
    #[serde(default)]
    count: Option<Json>,
}

fn is_task(task: &Json) -> bool {
    TaskView::deserialize(task)
        .is_ok_and(|t| matches!(t.name, Some(Json::String(name)) if name == TASK))
}

/// The schedule and the count of backups of Zeabur's task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTimes {
    /// The cron expression.
    pub schedule: Option<String>,
    /// How many backups it keeps.
    pub count: Option<u32>,
}

/// Zeabur's task in the spec of `object`, the cluster as written; none when it has none.
#[must_use]
pub fn scheduled_task(object: &Json) -> Option<TaskTimes> {
    let spec: ClusterBackup = spec_of(object).ok()?;
    let task = spec.backup?.tasks?.into_iter().find(is_task)?;
    let task = TaskView::deserialize(&task).ok()?;
    Some(TaskTimes {
        schedule: match task.schedule {
            Some(Json::String(s)) => Some(s),
            _ => None,
        },
        count: match task.retention.and_then(|r| r.count) {
            Some(Json::Number(n)) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
            Some(Json::String(s)) => s.trim().parse().ok(),
            _ => None,
        },
    })
}

#[derive(Debug, Default, Deserialize)]
struct ClusterBackup {
    #[serde(default)]
    backup: Option<TasksView>,
}

#[derive(Debug, Default, Deserialize)]
struct TasksView {
    #[serde(default)]
    tasks: Option<Vec<Json>>,
}

/// Where the backups of the cluster `name` go.
#[must_use]
pub fn storage(name: &str, target: &Target) -> Storage {
    let region = target.region.trim();
    Storage {
        type_: Some("s3".to_owned()),
        s3: Some(S3 {
            bucket: Some(target.bucket.trim().to_owned()),
            prefix: Some(target.folder(name)),
            endpoint_url: Some(target.endpoint.trim().to_owned()),
            credentials_secret: Some(Names::of(name).secret),
            region: Some(
                if region.is_empty() {
                    "us-east-1"
                } else {
                    region
                }
                .to_owned(),
            ),
            force_path_style: Some(true),
        }),
    }
}

/// Zeabur's task: logical backups as the target's time says, as many as cover its days.
#[must_use]
pub fn task(target: &Target) -> Task {
    let runs = if target.time.weekly {
        target.keep_days.div_ceil(7)
    } else {
        target.keep_days
    };
    Task {
        name: TASK.to_owned(),
        enabled: true,
        schedule: Some(target.time.cron(false)),
        storage_name: Some(STORAGE.to_owned()),
        retention: Some(Retention {
            count: Some(i64::from(runs)),
            type_: Some("count".to_owned()),
            delete_from_storage: Some(true),
        }),
        keep: None,
        type_: Some("logical".to_owned()),
    }
}

/// One logical backup of the cluster `cluster` now to `storage`, named `name`.
#[must_use]
pub fn backup(cluster: &str, storage: &str, name: &str) -> PerconaServerMongoDBBackup {
    PerconaServerMongoDBBackup::new(
        name,
        BackupSpec {
            cluster_name: cluster.to_owned(),
            storage_name: Some(storage.to_owned()),
            type_: Some("logical".to_owned()),
        },
    )
}

/// Backups of the cluster `name` on: Zeabur's storage and task as `target` says, where they
/// differ from `current`, the form as they are, so what the form does not set stays.
///
/// # Errors
///
/// When the storage or task does not serialize.
pub fn with_backups(
    spec: &mut ClusterEdit,
    name: &str,
    target: &Target,
    current: Option<&Target>,
) -> Result<(), serde_json::Error> {
    let mut backup = spec.backup.clone().unwrap_or_default();
    let mut tasks = backup.tasks.clone().unwrap_or_default();
    let before = current.map(|c| object(&task(c))).transpose()?;
    let own = tasks.iter().position(is_task);
    let task = Json::Object(patched(
        own.and_then(|i| tasks.get(i)),
        &object(&task(target))?,
        &before.unwrap_or_default(),
    ));
    match own.and_then(|i| tasks.get_mut(i)) {
        Some(slot) => *slot = task,
        None => tasks.push(task),
    }
    let mut storages = backup.storages.clone().unwrap_or_default();
    let before = current.map(|c| object(&storage(name, c))).transpose()?;
    let written = patched(
        storages.get(STORAGE),
        &object(&storage(name, target))?,
        &before.unwrap_or_default(),
    );
    storages.insert(STORAGE.to_owned(), Json::Object(written));
    enable_backup(&mut backup);
    backup.storages = Some(storages);
    backup.tasks = Some(tasks);
    spec.backup = Some(backup);
    Ok(())
}

fn enable_backup(backup: &mut BackupEdit) {
    backup.enabled = Some(true);
    backup
        .image
        .get_or_insert_with(|| Json::String(PBM_IMAGE.to_owned()));
}

/// Backups off: the agents stop, and the storage and tasks stay for turning them on again.
pub fn without_backups(spec: &mut ClusterEdit) {
    spec.backup.get_or_insert_default().enabled = Some(false);
}

/// The name of the first restore into the cluster `cluster`.
pub(super) fn restore_name(cluster: &str) -> String {
    format!("{cluster}-restore")
}

/// The spec of the copy `name` that starts from a backup, whose users are in the Secret `users`,
/// and the restore of the backup at `destination` into it.
///
/// `recorded` is the storage as the backup has it: the backup may be in an earlier one than the
/// cluster's. Its keys are those of the Secret `keys`, the one the cluster uses now.
///
/// A logical dump holds the system users, so `users` has the original's values. The operator runs
/// a restore through the backup agents, so the copy has them on even when the original has not,
/// without scheduled tasks.
///
/// # Errors
///
/// When the recorded storage does not read.
pub fn restore(
    spec: &mut ClusterEdit,
    name: &str,
    users: String,
    version: Option<&str>,
    recorded: Option<&Json>,
    keys: Option<&str>,
    destination: &str,
) -> Result<PerconaServerMongoDBRestore, serde_json::Error> {
    let s3 = recorded
        .map(|storage| -> Result<Json, serde_json::Error> {
            let mut storage = Object::deserialize(storage)?;
            if let Some(keys) = keys {
                storage.insert(
                    "credentialsSecret".to_owned(),
                    Json::String(keys.to_owned()),
                );
            }
            Ok(Json::Object(storage))
        })
        .transpose()?;
    let backup = spec.backup.get_or_insert_default();
    enable_backup(backup);
    backup.tasks = Some(Vec::new());
    spec.secrets.get_or_insert_default().users = Some(users);
    per_thread_caches(spec, version);
    Ok(PerconaServerMongoDBRestore::new(
        &restore_name(name),
        RestoreSpec {
            cluster_name: Some(name.to_owned()),
            backup_source: Some(BackupSource {
                type_: Some("logical".to_owned()),
                destination: Some(destination.to_owned()),
                s3,
            }),
        },
    ))
}

/// The first replica set with `members`, `resources` when given, and volumes of `storage`.
///
/// A volume grows only with `enableVolumeExpansion`, and fewer than three members needs
/// `unsafeFlags.replsetSize`. <https://docs.percona.com/percona-operator-for-mongodb/scaling.html>
pub fn reshape(
    spec: &mut ClusterEdit,
    members: i64,
    resources: Option<Json>,
    storage: &str,
    current_storage: Option<&str>,
) {
    let mut replsets = spec.replsets.clone().unwrap_or_default();
    let mut first = if replsets.is_empty() {
        ReplsetEdit::default()
    } else {
        replsets.remove(0)
    };
    first.size = Some(members);
    if resources.is_some() {
        first.resources = resources;
    }
    first
        .volume_spec
        .get_or_insert_default()
        .persistent_volume_claim
        .get_or_insert_default()
        .ask_for(storage);
    replsets.insert(0, first);
    spec.replsets = Some(replsets);
    if current_storage != Some(storage) {
        spec.enable_volume_expansion = Some(true);
    }
    let mut flags = spec.unsafe_flags.clone().unwrap_or_default();
    flags.remove("replsetSize");
    if members < 3 {
        flags.insert("replsetSize".to_owned(), Json::Bool(true));
    }
    spec.unsafe_flags = (!flags.is_empty()).then_some(flags);
}

/// When the operator asks for a newer release, for a cluster without a schedule: as the catalog's
/// template.
const UPDATE_SCHEDULE: &str = "0 2 * * *";

/// The `apply` that turns automatic updates off.
const UPDATES_OFF: &str = "disabled";

/// The `apply` that turns the automatic updates of a cluster of `version` (`8.0.32-14`) on or off.
///
/// When on, they stay on its release line: a bare `recommended` could move the cluster to another
/// major version. None when the version names no release line.
#[must_use]
pub fn updates(on: bool, version: Option<&str>) -> Option<String> {
    if on {
        Some(format!("{}-recommended", release_line(version?)?))
    } else {
        Some(UPDATES_OFF.to_owned())
    }
}

/// Sets which releases the operator moves the cluster to, and when it asks if that is not set.
pub fn automatic_updates(spec: &mut ClusterEdit, apply: String) {
    let options = spec.upgrade_options.get_or_insert_default();
    let scheduled = matches!(&options.schedule, Some(Json::String(s)) if !s.is_empty());
    if apply != UPDATES_OFF && !scheduled {
        options.schedule = Some(Json::String(UPDATE_SCHEDULE.to_owned()));
    }
    options.apply = Some(Json::String(apply));
}

/// `8.0` of `8.0.32-14`.
fn release_line(version: &str) -> Option<String> {
    let mut parts = version.split('.');
    let line = [parts.next()?, parts.next()?];
    line.iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        .then(|| line.join("."))
}

// Percona's image sets glibc.pthread.rseq=0 for TCMalloc's per-CPU caches. mongod 8 does not
// start with them on Linux 6.19 and later; with rseq=1 TCMalloc uses per-thread caches.
// https://jira.mongodb.org/browse/SERVER-121912
const TUNABLES: &str = "GLIBC_TUNABLES";
const RSEQ: &str = "glibc.pthread.rseq=";
const PER_THREAD: &str = "glibc.pthread.rseq=1";

/// MongoDB 8 or later, from a version label (`8.0`), a version (`8.0.32-14`) or an image.
pub(super) fn mongo_8_or_later(version: &str) -> bool {
    version
        .split(':')
        .find_map(|part| {
            let (major, _) = part.split_once('.')?;
            (!major.is_empty() && major.bytes().all(|b| b.is_ascii_digit()))
                .then(|| major.parse::<u64>().ok())
                .flatten()
        })
        .is_some_and(|major| major >= 8)
}

/// The variable `name` with `value` gives `mongod` per-thread caches.
pub(super) fn sets_per_thread_caches(name: &str, value: &str) -> bool {
    name == TUNABLES && value.split(':').any(|t| t == PER_THREAD)
}

fn has_per_thread_caches(replset: &ReplsetEdit) -> bool {
    replset.env.iter().flatten().any(|e| {
        matches!((&e.name, &e.value), (Some(name), Some(Json::String(value)))
            if sets_per_thread_caches(name, value))
    })
}

/// `env` with `GLIBC_TUNABLES` keeping rseq in glibc; other tunables stay.
fn with_per_thread_caches(env: Vec<EnvEdit>) -> Vec<EnvEdit> {
    let Some(at) = env.iter().position(|e| e.name.as_deref() == Some(TUNABLES)) else {
        let mut env = env;
        env.push(tunables(PER_THREAD.to_owned()));
        return env;
    };
    env.into_iter()
        .enumerate()
        .map(|(i, e)| {
            if i != at {
                return e;
            }
            let others = match &e.value {
                Some(Json::String(v)) => v
                    .split(':')
                    .filter(|t| !t.is_empty() && !t.starts_with(RSEQ))
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            tunables([others, vec![PER_THREAD.to_owned()]].concat().join(":"))
        })
        .collect()
}

fn tunables(value: String) -> EnvEdit {
    EnvEdit {
        name: Some(TUNABLES.to_owned()),
        value: Some(Json::String(value)),
        rest: Object::new(),
    }
}

/// Each replica set of a MongoDB 8 with per-thread caches; `version` counts when the spec names
/// no image. Nothing changes for an earlier MongoDB.
pub fn per_thread_caches(spec: &mut ClusterEdit, version: Option<&str>) {
    let image = match &spec.image {
        Some(Json::String(image)) => Some(image.as_str()),
        _ => None,
    };
    if !image.or(version).is_some_and(mongo_8_or_later) {
        return;
    }
    let replsets = spec.replsets.take().unwrap_or_default();
    spec.replsets = Some(
        replsets
            .into_iter()
            .map(|r| {
                if has_per_thread_caches(&r) {
                    r
                } else {
                    let env = with_per_thread_caches(r.env.clone().unwrap_or_default());
                    ReplsetEdit {
                        env: Some(env),
                        ..r
                    }
                }
            })
            .collect(),
    );
}

/// The keys Secret, and the storage and task in the cluster's spec.
pub(crate) fn set_up_backups(
    database: &Database,
    target: &Target,
    current: Option<&Target>,
    keys: KeysSecret,
) -> Changes {
    let mut changes = key_changes(database, target, keys)?;
    changes
        .extend(database.try_edit(|spec| with_backups(spec, &database.id.name, target, current))?);
    Ok(changes)
}

/// The backup agents off.
pub(crate) fn stop_backups(database: &Database) -> Changes {
    Ok(Vec::from_iter(database.edit(without_backups)?))
}

/// A `PerconaServerMongoDBBackup` named `name`, once the members run with the backup agents.
pub(crate) fn back_up_now(database: &Database, name: &str) -> Result<Change, NoChange> {
    if !database.backups.ready {
        return Err(NoChange::Refused(format!(
            "Wait for database {} to restart with backups before backing it up.",
            database.id.name
        )));
    }
    let store = database.backups.store.as_ref();
    let storage = store.map_or(STORAGE, |s| s.name.as_str());
    let backup = backup(&database.id.name, storage, name);
    created(
        &labelled(backup, &database.id.name),
        "PerconaServerMongoDBBackup",
    )
}

/// The account of its Pods, the copy, and the restore of the backup into it.
pub(crate) fn restored(
    source: &Database,
    _namespace: &str,
    name: &str,
    metadata: ObjectMeta,
    start: &Start,
) -> Result<Copy, serde_json::Error> {
    let Start::Backup(backup) = start else {
        return Ok(Copy::default());
    };
    let mut spec: ClusterEdit = spec_of(&source.object)?;
    let runners = spec.replsets.iter_mut().flatten();
    let own = own_account(
        &source.id.name,
        name,
        runners.map(|r| &mut r.service_account_name),
    );
    let users = KeptSecret {
        from: source.overview.connection.secret_name.clone(),
        into: format!("{name}-secrets"),
    };
    let recorded = match &backup.recorded {
        Some(Recorded::Storage(storage)) => Some(storage),
        _ => None,
    };
    let store = source.backups.store.as_ref();
    let mut restore = restore(
        &mut spec,
        name,
        users.into.clone(),
        source.overview.version.as_deref(),
        recorded,
        store.and_then(|s| s.secret_name.as_deref()),
        &backup.from,
    )?;
    restore.metadata.labels = Some(made_for(name));
    let mut objects: Vec<Json> = own
        .map(serde_json::to_value)
        .transpose()?
        .into_iter()
        .collect();
    objects.push(database(source, metadata, &spec)?);
    objects.push(serde_json::to_value(restore)?);
    Ok(Copy {
        objects,
        kept: vec![users],
    })
}

/// The server image that `object` runs.
pub(crate) fn image(object: &Json) -> Option<String> {
    let image = spec_of::<ClusterEdit>(object).ok()?.image?;
    image.as_str().map(str::to_owned)
}

/// `database` with the server image `image`.
pub(crate) fn set_image(database: &Database, image: &str) -> Edit {
    database.edit(|spec: &mut ClusterEdit| spec.image = Some(image.into()))
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;
    use crate::database_backups::{DEFAULT_TIME, Time};

    #[test]
    fn automatic_updates_stay_on_the_release_line_and_keep_the_other_options() {
        let options = |spec: &ClusterEdit| to_value(&spec.upgrade_options).unwrap();
        let mut spec = ClusterEdit::default();
        automatic_updates(&mut spec, updates(true, Some("8.0.32-14")).unwrap());
        assert_eq!(
            options(&spec),
            json!({"apply": "8.0-recommended", "schedule": "0 2 * * *"})
        );

        let mut spec: ClusterEdit = from_value(json!({"upgradeOptions":
            {"apply": "recommended", "schedule": "0 5 * * 0", "setFCV": true}}))
        .unwrap();
        automatic_updates(&mut spec, updates(false, None).unwrap());
        assert_eq!(
            options(&spec),
            json!({"apply": "disabled", "schedule": "0 5 * * 0", "setFCV": true})
        );
        for unknown in [None, Some("latest"), Some("8"), Some("v8.0")] {
            assert_eq!(updates(true, unknown), None, "{unknown:?}");
        }
    }

    fn target() -> Target {
        Target {
            endpoint: "http://s3.test:8333".to_owned(),
            bucket: "backups".to_owned(),
            path: String::new(),
            region: String::new(),
            access_key: "id".to_owned(),
            secret_key: "secret".to_owned(),
            destination: None,
            time: DEFAULT_TIME,
            keep_days: 7,
        }
    }

    #[test]
    fn a_restored_copy_runs_the_backup_agent_with_an_image() {
        for (backup, expected) in [
            (json!({}), PBM_IMAGE),
            (json!({"image":"mine:1"}), "mine:1"),
        ] {
            let mut spec: ClusterEdit = from_value(json!({"backup":backup})).unwrap();
            restore(
                &mut spec,
                "copy",
                "users".into(),
                None,
                None,
                None,
                "s3://bucket/db",
            )
            .unwrap();
            assert_eq!(to_value(spec.backup).unwrap()["image"], expected);
        }
    }

    #[test]
    fn backups_are_the_storage_and_a_weekly_task_in_the_spec() {
        let mut spec: ClusterEdit = from_value(json!({
            "replsets": [{"name": "rs0", "size": 1}],
            "backup": {"enabled": false, "image": "pbm:1"},
        }))
        .unwrap();
        let weekly = Target {
            time: Time {
                weekly: true,
                ..DEFAULT_TIME
            },
            keep_days: 30,
            ..target()
        };
        with_backups(&mut spec, "mongo", &weekly, None).unwrap();
        assert_eq!(
            to_value(&spec.backup).unwrap(),
            json!({
                "enabled": true,
                "image": "pbm:1",
                "storages": {"backups": {"type": "s3", "s3": {
                    "bucket": "backups",
                    "prefix": "mongo",
                    "endpointUrl": "http://s3.test:8333",
                    "region": "us-east-1",
                    "credentialsSecret": "mongo-backups-s3",
                    "forcePathStyle": true,
                }}},
                "tasks": [{
                    "name": "scheduled",
                    "enabled": true,
                    "schedule": "0 3 * * 0",
                    "storageName": "backups",
                    "type": "logical",
                    "retention": {"type": "count", "count": 5, "deleteFromStorage": true},
                }],
            })
        );
        assert_eq!(
            to_value(&spec.replsets).unwrap(),
            json!([{"name": "rs0", "size": 1}])
        );
    }

    #[test]
    fn an_edit_changes_the_task_in_place_and_keeps_another() {
        let live = json!({"backup": {
            "enabled": true,
            "storages": {"backups": {"type": "s3", "s3": {"bucket": "backups", "prefix": "db", "region": "us-east-1"}}},
            "tasks": [
                {"name": "scheduled", "schedule": "0 3 * * 0", "retention": {"type": "count", "count": 90, "deleteFromStorage": true}},
                {"name": "mine"},
            ],
        }});
        let object = json!({"spec": live});
        let times = scheduled_task(&object).unwrap();
        assert_eq!(times.count, Some(90));
        let mut spec: ClusterEdit = spec_of(&object).unwrap();
        let current = Target {
            path: "db".to_owned(),
            keep_days: 90,
            time: Time::of_cron("0 3 * * 0").unwrap(),
            ..target()
        };
        let moved = Target {
            bucket: "other".to_owned(),
            ..current.clone()
        };
        with_backups(&mut spec, "db", &moved, Some(&current)).unwrap();
        let backup = to_value(&spec.backup).unwrap();
        assert_eq!(
            backup["storages"]["backups"]["s3"],
            json!({"bucket": "other", "prefix": "db", "region": "us-east-1"})
        );
        assert_eq!(backup["tasks"][1], json!({"name": "mine"}));
        assert_eq!(backup["tasks"][0]["retention"]["count"], 90);
        without_backups(&mut spec);
        assert_eq!(spec.backup.as_ref().and_then(|b| b.enabled), Some(false));
    }

    #[test]
    fn a_missing_task_comes_back_whole() {
        let object = json!({"spec": {"backup": {"enabled": true, "tasks": [{"name": "mine"}]}}});
        let mut spec: ClusterEdit = spec_of(&object).unwrap();
        with_backups(&mut spec, "db", &target(), Some(&target())).unwrap();
        let tasks = to_value(&spec.backup).unwrap()["tasks"].clone();
        assert_eq!(tasks[0], json!({"name": "mine"}));
        assert_eq!(tasks[1]["retention"]["count"], 7);
        assert_eq!(tasks[1]["schedule"], "0 3 * * *");
    }

    #[test]
    fn reshaping_sets_the_first_replica_set_and_the_flags() {
        let mut spec: ClusterEdit = from_value(json!({
            "replsets": [{"name": "rs0", "size": 1}],
            "unsafeFlags": {"replsetSize": true},
        }))
        .unwrap();
        reshape(&mut spec, 3, None, "4Gi", Some("2Gi"));
        let shaped = to_value(&spec).unwrap();
        assert_eq!(
            shaped["replsets"][0],
            json!({"name": "rs0", "size": 3, "volumeSpec": {"persistentVolumeClaim": {"resources": {"requests": {"storage": "4Gi"}}}}})
        );
        assert_eq!(shaped["enableVolumeExpansion"], true);
        assert!(shaped.get("unsafeFlags").is_none());
        let mut one: ClusterEdit = from_value(json!({"replsets": [{"name": "rs0"}]})).unwrap();
        reshape(&mut one, 1, None, "2Gi", Some("2Gi"));
        assert_eq!(
            one.unsafe_flags,
            from_value(json!({"replsetSize": true})).unwrap()
        );
        assert_eq!(one.enable_volume_expansion, None);
    }

    #[test]
    fn mongodb_8_gets_per_thread_caches_and_keeps_other_tunables() {
        let mut eight: ClusterEdit = from_value(json!({"replsets": [{"name": "rs0", "env": [
            {"name": "GLIBC_TUNABLES", "value": "glibc.malloc.arena_max=2:glibc.pthread.rseq=0"},
        ]}]}))
        .unwrap();
        per_thread_caches(&mut eight, Some("8.0.32-14"));
        assert_eq!(
            to_value(&eight.replsets).unwrap()[0]["env"],
            json!([{"name": "GLIBC_TUNABLES", "value": "glibc.malloc.arena_max=2:glibc.pthread.rseq=1"}])
        );
        let mut bare: ClusterEdit = from_value(json!({"replsets": [{"name": "rs0"}]})).unwrap();
        per_thread_caches(&mut bare, Some("percona/percona-server-mongodb:8.0.4"));
        assert_eq!(
            to_value(&bare.replsets).unwrap()[0]["env"],
            json!([{"name": "GLIBC_TUNABLES", "value": "glibc.pthread.rseq=1"}])
        );
        let mut seven: ClusterEdit = from_value(json!({"replsets": [{"name": "rs0"}]})).unwrap();
        let before = seven.clone();
        per_thread_caches(&mut seven, Some("7.0.43-23"));
        assert_eq!(seven, before);
    }
}
