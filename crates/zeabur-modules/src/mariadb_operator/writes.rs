//! What Zeabur writes for a `MariaDB`: the scheduled `Backup`, a `Backup` now, and edits of the
//! database's spec.

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use zeabur_model::kernel::digest::{hex, sha256};
use zeabur_plan::Change;

use super::crd::{
    Backup, BackupSpec, BackupStorage, Capabilities, MariaDbRef, PodMetadata, PodSecurityContext,
    S3, Schedule, SeccompProfile, SecretKeySelector, SecurityContext, SqlJob, SqlJobServer,
    SqlJobSpec, Tls,
};
use crate::backups::{Location, Recorded};
use crate::changes::{Changes, Edit, NoChange, created, write_object};
use crate::database_backups::{KeysSecret, Names, Target, key_changes, split_destination, write};
use crate::database_restore::{Copy, KeptSecret, Start, database, made_for, own_account};
use crate::databases::{Database, labelled};
use crate::merge_patch::{Json, Object, SizeEdit, set, spec_of};

/// The label of a catalogue template's Pods.
const TEMPLATE_LABEL: &str = "templates.zeabur.com/template";

/// The user and group of mariadb-operator's Jobs.
const USER: i64 = 999;

/// Loads the users once the restore has written them, whether it runs before, during or after it.
///
/// A dump makes the tables of `mysql` again in the order of their names, and `time_zone` is the
/// first after `tables_priv`, the last with rights. It leaves out `sys`, so `sys_config` keeps the
/// time the server was set up. A dump without `mysql` has no users: the wait then ends by itself.
const LOAD_USERS: &str = "\
DELIMITER //
BEGIN NOT ATOMIC
  DECLARE stop DATETIME DEFAULT NOW() + INTERVAL 1 DAY;
  WHILE NOW() < stop AND NOT EXISTS (
    SELECT 1
    FROM information_schema.TABLES setup,
      information_schema.TABLES rights,
      information_schema.TABLES following
    WHERE setup.TABLE_SCHEMA = 'sys' AND setup.TABLE_NAME = 'sys_config'
      AND rights.TABLE_SCHEMA = 'mysql' AND rights.TABLE_NAME = 'tables_priv'
      AND following.TABLE_SCHEMA = 'mysql' AND following.TABLE_NAME = 'time_zone'
      AND rights.CREATE_TIME > setup.CREATE_TIME
      AND following.CREATE_TIME >= rights.CREATE_TIME
  ) DO
    DO SLEEP(1);
  END WHILE;
  FLUSH PRIVILEGES;
END//
";

/// The host of `endpoint`, without its scheme, and TLS to it from the scheme.
fn host(endpoint: &str) -> (String, bool) {
    let host = endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"))
        .unwrap_or(endpoint)
        .trim_end_matches('/');
    (host.to_owned(), endpoint.starts_with("https://"))
}

/// mariadb-operator's S3 storage: the endpoint without its scheme, TLS from it.
fn storage(bucket: &str, prefix: &str, endpoint: &str, region: &str, secret: &str) -> S3 {
    let (host, tls) = host(endpoint);
    let key = |key: &str| SecretKeySelector {
        name: Some(secret.to_owned()),
        key: Some(key.to_owned()),
    };
    S3 {
        bucket: bucket.to_owned(),
        prefix: Some(prefix.to_owned()),
        endpoint: host,
        region: Some(
            if region.is_empty() {
                "us-east-1"
            } else {
                region
            }
            .to_owned(),
        ),
        tls: Some(Tls {
            enabled: Some(tls),
            ca_secret_key_ref: None,
        }),
        access_key_id_secret_key_ref: Some(key("AWS_ACCESS_KEY_ID")),
        secret_access_key_secret_key_ref: Some(key("AWS_SECRET_ACCESS_KEY")),
        session_token_secret_key_ref: None,
        ssec: None,
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodLabels {
    #[serde(default)]
    pod_metadata: Option<LabelsView>,
}

#[derive(Debug, Default, Deserialize)]
struct LabelsView {
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
}

/// The labels of a backup's Pods: `app.kubernetes.io/component: backup`, and the template label of
/// the database's Pods, so that a catalogue template's NetworkPolicies let them reach the
/// database and the backup store.
fn backup_pods(object: &Json) -> PodMetadata {
    let template = spec_of::<PodLabels>(object)
        .ok()
        .and_then(|s| s.pod_metadata?.labels?.remove(TEMPLATE_LABEL))
        .filter(|value| !value.is_empty());
    let mut labels = BTreeMap::from([(
        "app.kubernetes.io/component".to_owned(),
        "backup".to_owned(),
    )]);
    labels.extend(template.map(|t| (TEMPLATE_LABEL.to_owned(), t)));
    PodMetadata { labels }
}

fn restricted_pod() -> PodSecurityContext {
    PodSecurityContext {
        run_as_non_root: Some(true),
        run_as_user: Some(USER),
        run_as_group: Some(USER),
        fs_group: Some(USER),
        fs_group_change_policy: Some("OnRootMismatch".to_owned()),
        seccomp_profile: Some(SeccompProfile {
            type_: "RuntimeDefault".to_owned(),
        }),
    }
}

fn restricted_container() -> SecurityContext {
    SecurityContext {
        allow_privilege_escalation: Some(false),
        capabilities: Some(Capabilities {
            drop: vec!["ALL".to_owned()],
        }),
    }
}

/// A `Backup` of the database `database`, `object` as written, named `name`, its Pods restricted.
fn backup_of(database: &str, object: &Json, name: &str, storage: BackupStorage) -> Backup {
    Backup::new(
        name,
        BackupSpec {
            maria_db_ref: MariaDbRef {
                name: database.to_owned(),
            },
            schedule: None,
            time_zone: None,
            max_retention: None,
            successful_jobs_history_limit: None,
            storage,
            compression: Some("gzip".to_owned()),
            pod_metadata: Some(backup_pods(object)),
            pod_security_context: Some(restricted_pod()),
            security_context: Some(restricted_container()),
        },
    )
}

/// Whether this schedule uses Zeabur's name and the database's keys.
#[must_use]
pub fn own_schedule(names: &Names, name: &str, spec: &BackupSpec) -> bool {
    let secret = spec
        .storage
        .s3
        .as_ref()
        .and_then(|s| s.secret_access_key_secret_key_ref.as_ref())
        .and_then(|r| r.name.as_ref());
    spec.schedule.is_some() && names.mariadb_schedule(name) && secret == Some(&names.secret)
}

/// The immutable part of a place, independent of the keys and schedule.
fn place(s3: &S3) -> String {
    let tls = s3.tls.as_ref().and_then(|t| t.enabled) == Some(true);
    let endpoint = super::endpoint(&s3.endpoint, tls);
    let prefix = s3.prefix.as_deref().unwrap_or_default();
    let region = s3.region.as_deref().unwrap_or("us-east-1");
    format!("{endpoint}\0{}\0{prefix}\0{region}", s3.bucket)
}

/// The Jobs of the backups that the operator keeps, 100 at most: a finished Job keeps its Pod.
fn jobs_kept(target: &Target) -> i32 {
    let runs = if target.time.weekly {
        target.keep_days.div_ceil(7)
    } else {
        target.keep_days
    };
    i32::try_from(runs.min(100)).unwrap_or(100)
}

/// Reuse a schedule at this place. A new place needs a new `Backup`: storage is immutable.
#[must_use]
pub fn scheduled_backup(
    database: &str,
    object: &Json,
    target: &Target,
    existing: &BTreeMap<String, BackupSpec>,
) -> Backup {
    let names = Names::of(database);
    let storage = storage(
        target.bucket.trim(),
        &target.folder(database),
        target.endpoint.trim(),
        target.region.trim(),
        &names.secret,
    );
    let wanted = place(&storage);
    let here = existing.iter().find(|(name, spec)| {
        own_schedule(&names, name, spec)
            && spec
                .storage
                .s3
                .as_ref()
                .is_some_and(|s3| place(s3) == wanted)
    });
    let mut backup = if let Some((name, spec)) = here {
        Backup::new(name, spec.clone())
    } else {
        let name = if existing.values().any(|s| s.schedule.is_some()) {
            let suffix = hex(&sha256(wanted.as_bytes())[..4]);
            format!("{database}-{suffix}")
        } else {
            names.schedule
        };
        backup_of(database, object, &name, BackupStorage { s3: Some(storage) })
    };
    let schedule = backup.spec.schedule.get_or_insert_with(|| Schedule {
        cron: String::new(),
        suspend: None,
    });
    schedule.cron = target.time.cron(false);
    if schedule.suspend == Some(true) {
        schedule.suspend = Some(false);
    }
    backup.spec.time_zone = Some("Etc/UTC".into());
    backup.spec.max_retention = Some(format!("{}h", u64::from(target.keep_days) * 24));
    // A backup is listed, and can be restored, while its Job exists.
    backup.spec.successful_jobs_history_limit = Some(jobs_kept(target));
    backup
}

/// One `Backup` of the database `database`, `object` as written, now, named `name`, to `s3`.
#[must_use]
pub fn backup(database: &str, object: &Json, s3: Option<&S3>, name: &str) -> Backup {
    backup_of(database, object, name, BackupStorage { s3: s3.cloned() })
}

/// The fields of a `MariaDB`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEdit {
    /// Its image, including the digest if pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How many members it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// Its replication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replication: Option<ReplicationEdit>,
    /// What each member asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Json>,
    /// Each member's volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<SizeEdit>,
    /// The ServiceAccount its Pods run as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_account_name: Option<String>,
    /// Where `root`'s password is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_password_secret_key_ref: Option<PasswordEdit>,
    /// Where the app user's password is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_secret_key_ref: Option<PasswordEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// Where a password is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordEdit {
    /// The Secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Whether the operator makes the password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate: Option<bool>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// Whether a `MariaDB` replicates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicationEdit {
    /// Whether it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// `spec.bootstrapFrom` of a copy.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BootstrapFrom {
    s3: Option<S3>,
    target_recovery_time: String,
}

/// The bucket of a backup at `place`, with the keys and the CA of `now`, the bucket the server's
/// backups go to. Its `region` is the one the backup was made
/// with.
#[must_use]
pub fn at_place(now: S3, place: &Location, region: Option<String>) -> S3 {
    let (bucket, prefix) = split_destination(Some(&place.destination));
    let (endpoint, tls) = host(place.endpoint.as_deref().unwrap_or_default());
    S3 {
        bucket,
        prefix: (!prefix.is_empty()).then_some(prefix),
        endpoint,
        region,
        tls: Some(Tls {
            enabled: Some(tls),
            ca_secret_key_ref: now.tls.and_then(|t| t.ca_secret_key_ref),
        }),
        ..now
    }
}

/// The spec of the copy that starts from the backup in `s3` that was made at `point`.
///
/// The dump holds the original's users with their passwords: the copy reads `root`'s from the
/// Secret `root` and the app user's from `app`, under the original's keys.
///
/// # Errors
///
/// When a field does not serialize.
pub fn restore(
    spec: &mut ClusterEdit,
    (root, app): (String, String),
    s3: Option<S3>,
    point: &str,
) -> Result<(), serde_json::Error> {
    spec.rest.remove("suspend");
    for (password, secret) in [
        (&mut spec.root_password_secret_key_ref, root),
        (&mut spec.password_secret_key_ref, app),
    ] {
        if let Some(password) = password {
            password.name = Some(secret);
            password.generate = Some(false);
        }
    }
    set(
        &mut spec.rest,
        "bootstrapFrom",
        &BootstrapFrom {
            s3,
            target_recovery_time: point.to_owned(),
        },
    )
}

/// The `SqlJob` that makes the copy `name` use the users of the backup it started from.
///
/// The restore writes them into the server's tables, which the server reads only at its start or
/// on `FLUSH PRIVILEGES`. Until then it knows no app user and the operator cannot set one up.
/// The operator can start this job before the restore, so the SQL itself waits for the users.
/// `object` is the original as written, and `spec` the copy's.
///
/// None when `root` has no password: a `SqlJob` needs one.
#[must_use]
pub fn load_users(name: &str, object: &Json, spec: &ClusterEdit) -> Option<SqlJob> {
    let password = spec.root_password_secret_key_ref.as_ref()?;
    Some(SqlJob::new(
        &format!("{name}-load-users"),
        SqlJobSpec {
            maria_db_ref: SqlJobServer {
                name: Some(name.to_owned()),
            },
            username: "root".to_owned(),
            password_secret_key_ref: SecretKeySelector {
                name: password.name.clone(),
                key: password.key.clone(),
            },
            sql: Some(LOAD_USERS.to_owned()),
            pod_metadata: Some(backup_pods(object)),
            pod_security_context: Some(restricted_pod()),
            security_context: Some(restricted_container()),
        },
    ))
}

/// The database with `members`, replicating when more than one, `resources` when given, and
/// volumes of `storage`.
pub fn reshape(spec: &mut ClusterEdit, members: i64, resources: Option<Json>, storage: &str) {
    spec.replicas = Some(members);
    if members > 1 {
        spec.replication.get_or_insert_default().enabled = Some(true);
    }
    if resources.is_some() {
        spec.resources = resources;
    }
    spec.storage.get_or_insert_default().size = Some(storage.to_owned());
}

/// The other schedules paused, the keys Secret, and the schedule at this place.
pub(crate) fn set_up_backups(
    database: &Database,
    target: &Target,
    _current: Option<&Target>,
    keys: KeysSecret,
) -> Changes {
    let schedules = &database.backups.mariadb;
    let backup = scheduled_backup(&database.id.name, &database.object, target, schedules);
    let next = backup.metadata.name.as_deref().unwrap_or_default();
    let before = schedules
        .get(next)
        .map(|spec| Backup::new(next, spec.clone()));
    if before
        .as_ref()
        .is_some_and(|b| b.spec.storage != backup.spec.storage || b.spec.schedule.is_none())
    {
        return Err(NoChange::Refused(format!(
            "Backup {next} already exists at a different location."
        )));
    }
    let mut changes = pause(database, Some(next))?;
    changes.extend(key_changes(database, target, keys)?);
    changes.extend(write(database, backup, before.as_ref())?);
    Ok(changes)
}

/// Every schedule paused.
pub(crate) fn stop_backups(database: &Database) -> Changes {
    pause(database, None)
}

/// A `Backup` named `name`, to where the backups of `database` go.
pub(crate) fn back_up_now(database: &Database, name: &str) -> Result<Change, NoChange> {
    let s3 = database.backups.mariadb_s3();
    let backup = backup(&database.id.name, &database.object, s3, name);
    created(&labelled(backup, &database.id.name), "Backup")
}

/// Pauses the other schedules before changing the shared keys or starting the next one.
fn pause(database: &Database, keep: Option<&str>) -> Changes {
    let names = Names::of(&database.id.name);
    let mut changes = Vec::new();
    for (name, spec) in &database.backups.mariadb {
        let Some(schedule) = &spec.schedule else {
            continue;
        };
        if keep == Some(name.as_str()) || schedule.suspend == Some(true) {
            continue;
        }
        if !own_schedule(&names, name, spec) {
            return Err(NoChange::Refused(format!(
                "Database {} already has a backup schedule named {name} outside Zeabur.",
                database.id.name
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

/// The account of its Pods, the copy, and the job that loads the users of the backup.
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
    let runner = std::iter::once(&mut spec.service_account_name);
    let own = own_account(&source.id.name, name, runner);
    let root = format!("{name}-root");
    let app = format!("{name}-app");
    let kept = [
        (&spec.root_password_secret_key_ref, &root),
        (&spec.password_secret_key_ref, &app),
    ]
    .into_iter()
    .filter_map(|(password, into)| {
        let from = password.as_ref()?.name.clone()?;
        let into = into.clone();
        Some(KeptSecret { from, into })
    })
    .collect();
    let region = match &backup.recorded {
        Some(Recorded::Region(region)) => Some(region.clone()),
        _ => None,
    };
    let s3 = source
        .backups
        .mariadb_s3()
        .cloned()
        .map(|now| at_place(now, &backup.place, region));
    restore(&mut spec, (root, app), s3, &backup.from)?;
    let mut objects: Vec<Json> = own
        .map(serde_json::to_value)
        .transpose()?
        .into_iter()
        .collect();
    objects.push(database(source, metadata, &spec)?);
    if let Some(mut job) = load_users(name, &source.object, &spec) {
        job.metadata.labels = Some(made_for(name));
        objects.push(serde_json::to_value(job)?);
    }
    Ok(Copy { objects, kept })
}

/// The server image that `object` runs.
pub(crate) fn image(object: &Json) -> Option<String> {
    spec_of::<ClusterEdit>(object).ok()?.image
}

/// `database` with the server image `image`.
pub(crate) fn set_image(database: &Database, image: &str) -> Edit {
    database.edit(|spec: &mut ClusterEdit| spec.image = Some(image.to_owned()))
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;
    use crate::database_backups::DEFAULT_TIME;

    fn object() -> Json {
        json!({"spec": {"podMetadata": {"labels": {TEMPLATE_LABEL: "wordpress"}}}})
    }

    fn target() -> Target {
        Target {
            endpoint: "http://s3.test:8333".to_owned(),
            bucket: "backups".to_owned(),
            path: String::new(),
            region: String::new(),
            access_key: String::new(),
            secret_key: String::new(),
            destination: None,
            time: DEFAULT_TIME,
            keep_days: 3,
        }
    }

    #[test]
    fn a_scheduled_backup_keeps_its_days_and_the_template_label() {
        let backup = scheduled_backup("db", &object(), &target(), &BTreeMap::new());
        let spec = to_value(backup.spec).unwrap();
        assert_eq!(spec["schedule"], json!({"cron": "0 3 * * *"}));
        assert_eq!(spec["timeZone"], "Etc/UTC");
        assert_eq!(spec["maxRetention"], "72h");
        assert_eq!(spec["storage"]["s3"]["endpoint"], "s3.test:8333");
        assert_eq!(spec["storage"]["s3"]["prefix"], "db");
        assert_eq!(spec["storage"]["s3"]["tls"], json!({"enabled": false}));
        assert_eq!(
            spec["podMetadata"],
            json!({"labels": {"app.kubernetes.io/component": "backup", TEMPLATE_LABEL: "wordpress"}})
        );
    }

    #[test]
    fn the_job_of_each_kept_backup_stays() {
        let kept = |keep_days, weekly| {
            let mut target = target();
            target.keep_days = keep_days;
            target.time.weekly = weekly;
            let backup = scheduled_backup("db", &object(), &target, &BTreeMap::new());
            to_value(backup.spec).unwrap()["successfulJobsHistoryLimit"].clone()
        };
        assert_eq!(kept(30, false), 30);
        assert_eq!(kept(30, true), 5);
        assert_eq!(kept(365, false), 100);
    }

    #[test]
    fn a_move_keeps_the_cronjob_name_within_the_original_limit() {
        let database = "d".repeat(42);
        let first = scheduled_backup(&database, &object(), &target(), &BTreeMap::new());
        let name = first.metadata.name.unwrap();
        assert_eq!(name.len(), 52);
        let existing = BTreeMap::from([(name.clone(), first.spec)]);
        let moved = Target {
            bucket: "second".to_owned(),
            ..target()
        };
        let next = scheduled_backup(&database, &object(), &moved, &existing)
            .metadata
            .name
            .unwrap();
        assert_ne!(next, name);
        assert!(next.len() <= name.len());
        assert!(Names::of(&database).mariadb_schedule(&next));
    }

    #[test]
    fn every_change_of_place_gets_a_distinct_schedule_but_normalized_settings_reuse_it() {
        let first = scheduled_backup("db", &object(), &target(), &BTreeMap::new());
        let existing = BTreeMap::from([("db-scheduled".to_owned(), first.spec)]);
        let name = |target| {
            scheduled_backup("db", &object(), &target, &existing)
                .metadata
                .name
                .unwrap()
        };
        let same = Target {
            path: "/db/".to_owned(),
            endpoint: "http://s3.test:8333/".to_owned(),
            region: "us-east-1".to_owned(),
            access_key: "new".to_owned(),
            ..target()
        };
        assert_eq!(name(same), "db-scheduled");
        let mut names = std::collections::BTreeSet::new();
        for moved in [
            Target {
                bucket: "second".to_owned(),
                ..target()
            },
            Target {
                path: "folder".to_owned(),
                ..target()
            },
            Target {
                region: "eu-west-1".to_owned(),
                ..target()
            },
            Target {
                endpoint: "http://other.test:8333".to_owned(),
                ..target()
            },
            Target {
                endpoint: "https://s3.test:8333".to_owned(),
                ..target()
            },
        ] {
            let next = name(moved);
            assert!(Names::of("db").mariadb_schedule(&next));
            assert!(names.insert(next));
        }
    }

    #[test]
    fn a_backup_now_goes_where_the_backups_go() {
        let s3: S3 = serde_json::from_value(json!({
            "bucket": "backups", "prefix": "db", "endpoint": "s3.test", "region": "eu",
            "tls": {"enabled": true, "caSecretKeyRef": {"name": "own-ca", "key": "ca.crt"}},
            "accessKeyIdSecretKeyRef": {"name": "own", "key": "id"},
            "secretAccessKeySecretKeyRef": {"name": "own", "key": "secret"}
        }))
        .unwrap();
        let spec =
            to_value(backup("db", &object(), Some(&s3), "db-20261023-010203")).unwrap()["spec"]
                .clone();
        assert_eq!(spec["mariaDbRef"], json!({"name": "db"}));
        assert_eq!(spec["storage"]["s3"], to_value(&s3).unwrap());
        assert!(spec.get("schedule").is_none());
    }
}
