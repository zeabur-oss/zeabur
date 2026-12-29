//! MOCO: MySQL clusters from `MySQLCluster` objects, and their backups to S3 [moco-usage].
//!
//! # As a database
//!
//! A `MySQLCluster` runs the StatefulSet `moco-<cluster>`, whose pods MOCO labels with
//! `app.kubernetes.io/name: mysql` and `app.kubernetes.io/instance: <cluster>`. Writes go through
//! the Service `moco-<cluster>-primary` on port 3306. Each member keeps its data in the claim
//! `mysql-data-moco-<cluster>-<n>`. `status.conditions` has `Initialized`, `Available` and
//! `Healthy`, and `status.syncedReplicas` counts the members in sync, the primary with them
//! [moco-crd]. `status.reconcileInfo.generation` is the generation of the last reconciliation
//! [moco-types], which the kstatus generic rule compares in place of `observedGeneration`
//! [kstatus-generic]. MOCO keeps its users' passwords in the Secret `moco-<cluster>`.
//! `moco-writable` (`WRITABLE_PASSWORD`) may create databases and users [moco-usage].
//!
//! # The app database
//!
//! MOCO makes no database. Zeabur's create plan adds the Job `<cluster>-app-setup`, which connects
//! as `moco-writable` and makes a database and a user of the same name, with access to that
//! database only. The annotations `zeabur.com/app-database` and `zeabur.com/app-secret` name the
//! database and the Secret that holds the user's password, key `password`. Services connect as
//! that user. A cluster without the annotations connects as `moco-writable`.
//!
//! # Backups
//!
//! `spec.backupPolicyName` names a `BackupPolicy`: the schedule, the bucket and the Job's
//! settings. MOCO runs it as the CronJob `moco-backup-<cluster>`; each backup is one of its Jobs.
//! MOCO keeps every backup: it has no retention [moco-backup]. `status.backup.time` is when the
//! last backup was taken, which a restore of it names as `spec.restore.restorePoint`. No status
//! names the bucket. The Job does: its arguments are `backup`, the options, then the bucket, the
//! namespace and the cluster [moco-backup-job].
//!
//! # Restores to a time
//!
//! The restore Job lists the bucket, loads the newest backup from `restorePoint` or before, and
//! applies the binary logs saved with it up to that time, in UTC and to the second. Each backup
//! saves the binary logs since the one before, so nothing after the newest backup can be restored,
//! and MOCO does not refuse a later time. When no backup is old enough the Job fails; only its log
//! says "no available backup" [moco-restore].
//!
//! [moco-usage]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md
//! [moco-crd]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/crd_mysqlcluster_v1beta2.md
//! [moco-backup]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/backup.md
//! [moco-backup-job]: https://github.com/cybozu-go/moco/blob/v0.37.0/controllers/mysqlcluster_controller.go
//! [moco-restore]: https://github.com/cybozu-go/moco/blob/v0.39.0/backup/restore.go
//! [moco-types]: https://github.com/cybozu-go/moco/blob/v0.37.0/api/v1beta2/mysqlcluster_types.go
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;
pub mod writes;

use std::collections::BTreeMap;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::Status as ApiStatus;
use zeabur_model::kernel::names::LABEL_DATABASE as DATABASE_LABEL;
use zeabur_model::readiness::{self, Condition, GenericStatus, Readiness, Status};

use self::crd::{BackupPolicy, ConditionStatus, MySQLCluster};
use crate::backups::{
    Location, Outcome, Recorded, Run, Schedule, Target, TargetKind, stored_and_newest,
};
use crate::database_standing::Standing;
use crate::databases::{
    self, AppUser, ArchiveBreak, ArchiveBreakReason, Backups, Connection, Database, Engine,
    RecoveryWindow, RestoreCause, State, Store,
};
use crate::{Module, NotReadable, Read, filled, try_parsed};

/// The `apiVersion` of MOCO's kinds, named in a gap.
const VERSION: &str = "moco.cybozu.com/v1beta2";

/// The module.
pub static MODULE: Module = Module {
    id: "moco",
    component: Some("moco"),
    capability: "mysql",
    reads: &[CLUSTERS, BACKUP_POLICIES],
    http: &[],
};

/// `moco.cybozu.com/v1beta2` `MySQLCluster`, in the project's namespace.
pub const CLUSTERS: Read = Read {
    group: "moco.cybozu.com",
    version: "v1beta2",
    resource: "mysqlclusters",
    kind: "MySQLCluster",
};

/// `moco.cybozu.com/v1beta2` `BackupPolicy`, in the project's namespace.
pub const BACKUP_POLICIES: Read = Read {
    group: "moco.cybozu.com",
    version: "v1beta2",
    resource: "backuppolicies",
    kind: "BackupPolicy",
};

/// MOCO's user that may create databases and users.
pub const WRITABLE: &str = "moco-writable";
/// The key of `moco-writable`'s password in the Secret `moco-<cluster>`.
pub const WRITABLE_KEY: &str = "WRITABLE_PASSWORD";

/// The state of a `MySQLCluster`: paused while `spec.offline` holds, else the kstatus generic
/// rule with `status.reconcileInfo.generation` as the observed generation, then its conditions.
/// A `MySQLCluster` with no status yet is not initialized: it is progressing.
/// The kstatus readiness of a `MySQLCluster`, by the generic rule.
fn readiness_of(cluster: &MySQLCluster) -> Readiness {
    let status = cluster.status.as_ref();
    let conditions = status.map_or(&[][..], |s| s.conditions.as_slice());
    let generic = GenericStatus {
        observed_generation: status
            .and_then(|s| s.reconcile_info)
            .and_then(|r| r.generation),
        conditions: conditions
            .iter()
            .map(|c| Condition {
                type_: c.kind.clone(),
                status: c.status.as_str().to_owned(),
                reason: c.reason.clone(),
                message: c.message.clone(),
                ..Condition::default()
            })
            .collect(),
    };
    readiness::generic(&cluster.metadata, &generic).readiness
}

fn state(cluster: &MySQLCluster, members: i64) -> State {
    if cluster.spec.offline == Some(true) {
        return State::Paused;
    }
    let status = cluster.status.as_ref();
    let conditions = status.map_or(&[][..], |s| s.conditions.as_slice());
    let holds = |kind: &str| {
        conditions
            .iter()
            .any(|c| c.kind == kind && c.status == ConditionStatus::True)
    };
    let synced = status.and_then(|s| s.synced_replicas).unwrap_or(0);
    match readiness_of(cluster).status {
        Status::InProgress => State::Progressing,
        Status::Current if holds("Healthy") => databases::by_members(members, synced),
        Status::Current if holds("Available") => State::Degraded,
        Status::Current if !holds("Initialized") => State::Progressing,
        Status::Current | Status::Failed => State::Failed,
    }
}

/// The annotation naming the app database and its user.
pub const APP_DATABASE: &str = "zeabur.com/app-database";
/// The annotation naming the Secret that holds the app user's password, key `password`.
pub const APP_SECRET: &str = "zeabur.com/app-secret";

fn app_user(meta: &ObjectMeta) -> Option<AppUser> {
    let annotations = meta.annotations.as_ref()?;
    let database = annotations.get(APP_DATABASE)?;
    Some(AppUser {
        username: database.clone(),
        database: Some(database.clone()),
        secret_name: annotations.get(APP_SECRET)?.clone(),
        password_key: "password".to_owned(),
    })
}

/// The app database must be ready before a service can connect.
fn with_setup(state: State, name: &str, jobs: &[Job]) -> (State, Option<String>) {
    let setup = format!("{name}-app-setup");
    let Some(job) = jobs
        .iter()
        .find(|j| j.metadata.name.as_ref() == Some(&setup))
    else {
        return (state, None);
    };
    let outcome = databases::job_outcome(job);
    if outcome == Outcome::Succeeded || state != State::Ready {
        (state, None)
    } else if outcome == Outcome::Failed {
        (
            State::Failed,
            Some(format!(
                "The Job {setup} could not make the app database. Its logs say why."
            )),
        )
    } else {
        (State::Progressing, None)
    }
}

/// A `BackupPolicy`, read. One that does not read keeps its name and labels, so the cluster that
/// names it still has a store, and its gap leaves the backups unknown.
struct PolicyRead {
    created_at: Option<Timestamp>,
    time_zone: Option<String>,
    name: Option<String>,
    labels_database: Option<String>,
    schedule: Option<String>,
    bucket: Option<String>,
    endpoint: Option<String>,
    secret: Option<String>,
}

/// `object` as a policy, and the gap when it does not read as a `BackupPolicy`.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
fn read_policy(object: &DynamicObject) -> (PolicyRead, Option<ApiStatus>) {
    let name = object.metadata.name.clone();
    let labels_database = object
        .metadata
        .labels
        .as_ref()
        .and_then(|l| l.get(DATABASE_LABEL))
        .cloned();
    match try_parsed::<BackupPolicy>(object) {
        Ok(policy) => {
            let config = &policy.spec.job_config;
            let read = PolicyRead {
                name,
                labels_database,
                created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
                schedule: filled(Some(&policy.spec.schedule)),
                time_zone: policy.spec.time_zone,
                bucket: filled(Some(&config.bucket_config.bucket_name)),
                endpoint: filled(config.bucket_config.endpoint_url.as_ref()),
                secret: config
                    .env_from
                    .first()
                    .and_then(|e| e.secret_ref.as_ref())
                    .and_then(|r| filled(r.name.as_ref())),
            };
            (read, None)
        }
        Err(error) => {
            let gap = ApiStatus::invalid_field(
                VERSION,
                "BackupPolicy",
                name.as_deref().unwrap_or_default(),
                "",
                &error.error,
            );
            let read = PolicyRead {
                name,
                labels_database,
                created_at: None,
                schedule: None,
                time_zone: None,
                bucket: None,
                endpoint: None,
                secret: None,
            };
            (read, Some(gap))
        }
    }
}

/// Where MOCO puts the backups of the cluster `name` in `bucket`.
fn destination(bucket: &str, namespace: &str, name: &str) -> String {
    format!("s3://{bucket}/moco/{namespace}/{name}")
}

/// Where a backup Job with this command line writes.
fn place(line: &[&str]) -> Option<(Location, Option<Recorded>)> {
    let words: Vec<&str> = line
        .iter()
        .copied()
        .filter(|word| !word.starts_with("--"))
        .collect();
    let &["backup", bucket, namespace, name] = words.as_slice() else {
        return None;
    };
    let location = Location {
        destination: destination(bucket, namespace, name),
        endpoint: line
            .iter()
            .find_map(|word| word.strip_prefix("--endpoint="))
            .map(str::to_owned),
    };
    Some((location, None))
}

/// The backups of the cluster `name`: the policy it names (or one Zeabur made for it), the last
/// backup it reports and its backup Jobs.
#[expect(
    clippy::too_many_arguments,
    reason = "the cluster's fields the backups need, read once by the caller"
)]
fn backups_of(
    namespace: &str,
    name: &str,
    named: Option<&String>,
    last_backup: Option<&String>,
    state: State,
    policies: &[PolicyRead],
    jobs: &[Job],
    errors: Vec<ApiStatus>,
) -> Backups {
    // A policy Zeabur made stays when backups are turned off, and the cluster no longer names it.
    let made_for = |p: &PolicyRead| p.labels_database.as_deref() == Some(name);
    let policy = policies
        .iter()
        .find(|p| named.map_or_else(|| made_for(p), |wanted| p.name.as_ref() == Some(wanted)));
    let Some(wanted) = named
        .cloned()
        .or_else(|| policy.and_then(|p| p.name.clone()))
    else {
        // A backup taken before the policy went is still in its bucket.
        return Backups {
            stored: last_backup.is_some(),
            errors,
            ..Backups::default()
        };
    };
    let store = Store {
        name: wanted.clone(),
        destination: policy
            .and_then(|p| p.bucket.as_ref())
            .map(|bucket| destination(bucket, namespace, name)),
        endpoint: policy.and_then(|p| p.endpoint.clone()),
        secret_name: policy.and_then(|p| p.secret.clone()),
        region: None,
        retention: None,
        in_use: named.is_some() && policy.is_some(),
    };
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
        engine: Some(Engine::Mysql),
    };
    let mut schedules: Vec<_> = policy
        .and_then(|p| p.schedule.clone())
        .map(|cron| Schedule {
            name: format!("{namespace}/{wanted}"),
            created_at: policy.and_then(|p| p.created_at),
            provider: MODULE.id.to_owned(),
            cron,
            paused: named.is_none(),
            time_zone: policy.and_then(|p| p.time_zone.clone()),
            targets: vec![target.clone()],
            note: None,
            ..Schedule::default()
        })
        .into_iter()
        .collect();
    let owners = [format!("moco-backup-{name}")];
    let mut runs = databases::job_runs(MODULE.id, &target, jobs, &owners, &mut schedules, place);
    let stored = runs.iter().any(Run::stored) || last_backup.is_some();
    stored_and_newest(&mut runs, 20);
    // The newest backup's binary logs are not in the bucket yet, so it restores to the time of
    // its dump, not the time the Job finished.
    if let (Some(run), Some(time)) = (
        runs.iter_mut().find(|r| r.outcome == Outcome::Succeeded),
        last_backup,
    ) {
        run.restore_from = Some(time.clone());
    }
    for run in &mut runs {
        run.check_place();
    }
    let recovery_window =
        last_backup
            .and_then(|time| time.parse().ok())
            .map(|time| RecoveryWindow {
                earliest_at: None,
                lag_seconds: 0,
                stopped_at: Some(time),
                archive_break: place_changed(&runs),
            });
    Backups {
        ready: errors.is_empty() && store.in_use && state == State::Ready,
        endpoints: store
            .destination
            .is_some()
            .then(|| store.endpoint.clone())
            .into_iter()
            .collect(),
        mariadb: BTreeMap::new(),
        store: Some(store),
        schedules,
        runs,
        stored,
        current: None,
        standing: Standing::default(),
        recovery_window,
        archive_failure: None,
        errors,
    }
}

/// The time a restore of `run` names.
fn point_of(run: &Run) -> Option<Timestamp> {
    run.restore_from.as_ref()?.parse().ok()
}

/// The times between the backups on both sides of each change of place in `runs`, newest first.
///
/// The old place has the binary logs up to the last dump in it. Only the time of the newest dump
/// is known, so they are taken to end where the Job of that last dump started.
fn place_changed(runs: &[Run]) -> Option<ArchiveBreak> {
    let stored: Vec<(Timestamp, Timestamp, &Location)> = runs
        .iter()
        .filter_map(|run| Some((run.started_at?, point_of(run)?, run.location.as_ref()?)))
        .collect();
    let mut changes = stored
        .iter()
        .zip(stored.iter().skip(1))
        .filter(|((_, _, new), (_, _, old))| new != old)
        .map(|((_, after, _), (before, ..))| (*before, *after));
    let (newest_before, after) = changes.next()?;
    Some(ArchiveBreak {
        reason: ArchiveBreakReason::NewPlace,
        at: changes
            .next_back()
            .map_or(newest_before, |(before, _)| before),
        complete_from: Some(after),
    })
}

/// Where a restore to `time` looks for its backup: the place of the newest backup from then or
/// before. A time before every listed backup is looked for where the oldest one is.
pub(crate) fn place_at(backups: &Backups, time: Timestamp) -> Option<Location> {
    let stored = || {
        backups
            .runs
            .iter()
            .filter_map(|run| Some((point_of(run)?, run.location.as_ref()?)))
    };
    stored()
        .find(|(at, _)| *at <= time)
        .or_else(|| stored().next_back())
        .map(|(_, place)| place.clone())
        .or_else(|| {
            let store = backups.store.as_ref()?;
            Some(Location {
                destination: store.destination.clone()?,
                endpoint: store.endpoint.clone(),
            })
        })
}

/// The name of the Job that restores into the cluster `name`.
#[must_use]
pub fn restore_job(name: &str) -> String {
    format!("moco-restore-{name}")
}

/// Adds to a failed restore of `database` what the restore Job's `log` says. The Job's own
/// condition only counts its attempts.
pub fn explain_restore(database: &mut Database, log: &str) {
    let Some(error) = log
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("Error: "))
    else {
        return;
    };
    if let Some(restored) = &mut database.restored
        && error == "no available backup"
    {
        restored.cause = Some(RestoreCause::NoEarlierBackup);
    }
    database.message = Some(format!(
        "The Job {} could not restore the backup: {error}",
        restore_job(&database.name)
    ));
}

/// One `MySQLCluster` as a database, with its `BackupPolicy` and its backup Jobs.
///
/// The `MySQLCluster` also stays as read for [`Database::object`], so an edit starts from every
/// field the cluster has. A `BackupPolicy` of it that does not read is a gap of the backups,
/// named in `Backups::errors`: what backups can do is not known, and the cluster still shows.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
///
/// # Errors
///
/// When the `MySQLCluster` or one of its backup Jobs does not read as its kind.
#[expect(
    clippy::too_many_lines,
    reason = "one object's fields, read top to bottom"
)]
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    policies: &[DynamicObject],
    jobs: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let cluster = try_parsed::<MySQLCluster>(object)?;
    let spec = &cluster.spec;
    let status = cluster.status.as_ref();
    let name = object.metadata.name.clone().unwrap_or_default();
    let named = filled(spec.backup_policy_name.as_ref());
    // Only this cluster's own policy, so another cluster's unreadable one does not hide this one.
    let (policies, gaps): (Vec<_>, Vec<_>) = policies
        .iter()
        .filter(|p| {
            let wanted = named.is_some() && named.as_deref() == p.metadata.name.as_deref();
            let made_for = p
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(DATABASE_LABEL))
                .is_some_and(|database| *database == name);
            wanted || made_for
        })
        .map(read_policy)
        .unzip();
    let jobs = jobs
        .iter()
        .map(try_parsed)
        .collect::<Result<Vec<Job>, _>>()?;
    let members = spec.replicas.unwrap_or(1);
    let (job, failure) = databases::restore_job(&jobs, &restore_job(&name), &object.metadata);
    let (state, job_problem) = if job == Outcome::Failed {
        (State::Failed, failure)
    } else {
        with_setup(state(&cluster, members), &name, &jobs)
    };
    let copy = if status.is_some_and(|s| s.restored_time.is_some()) {
        Outcome::Succeeded
    } else if job == Outcome::Succeeded {
        Outcome::Unknown
    } else {
        job
    };
    let conditions = status.map_or(&[][..], |s| s.conditions.as_slice());
    let healthy = conditions.iter().find(|c| c.kind == "Healthy");
    let mysqld = spec
        .pod_template
        .spec
        .containers
        .iter()
        .find(|c| c.name.as_deref() == Some("mysqld"));
    let image = mysqld.and_then(|c| c.image.clone());
    let claim = spec
        .volume_claim_templates
        .iter()
        .find(|c| c.metadata.name.as_deref() == Some("mysql-data"))
        .map(|c| &c.spec);
    let last_backup = status
        .and_then(|s| s.backup.as_ref())
        .and_then(|b| filled(b.time.as_ref()));
    let app = app_user(&object.metadata).unwrap_or_else(|| AppUser {
        username: WRITABLE.to_owned(),
        database: None,
        secret_name: format!("moco-{name}"),
        password_key: WRITABLE_KEY.to_owned(),
    });
    Ok(Database {
        display_name: databases::display_name(&object.metadata),
        provenance: zeabur_graph::provenance(&object.metadata),
        group: None,
        origin: zeabur_model::ObjectReference::complete(
            "moco.cybozu.com/v1beta2",
            "MySQLCluster",
            Some(namespace),
            &name,
        ),
        engine: Engine::Mysql,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", CLUSTERS.group, CLUSTERS.version),
        api_group: CLUSTERS.group.to_owned(),
        api_group_version: CLUSTERS.version.to_owned(),
        kind: CLUSTERS.kind.to_owned(),
        resource: CLUSTERS.resource.to_owned(),
        state,
        readiness: Some(readiness_of(&cluster)),
        conditions: crate::conditions(object)?,
        phase: healthy.and_then(|c| c.reason.clone()),
        message: job_problem.or_else(|| {
            healthy
                .filter(|c| c.status != ConditionStatus::True)
                .and_then(|c| filled(c.message.as_ref()))
        }),
        members,
        ready: status.and_then(|s| s.synced_replicas).unwrap_or(0),
        primary: (!conditions.is_empty())
            .then(|| status.and_then(|s| s.current_primary_index))
            .flatten()
            .map(|index| format!("moco-{name}-{index}")),
        version: image.as_deref().and_then(databases::tag).map(str::to_owned),
        patch_version: None,
        automatic_updates: None,
        image,
        storage: claim
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| r.requests.get("storage"))
            .and_then(databases::quantity),
        storage_class: claim.and_then(|c| filled(c.storage_class_name.as_ref())),
        claims: Vec::new(),
        resources: mysqld.and_then(|c| c.resources.clone()),
        connection: Connection {
            host: format!("moco-{name}-primary.{namespace}.svc"),
            port: 3306,
            database: app.database.clone(),
            username: Some(app.username.clone()),
            secret_name: app.secret_name.clone(),
            username_key: None,
            password_key: app.password_key.clone(),
            options: None,
        },
        app: Some(app),
        backups: backups_of(
            namespace,
            &name,
            named.as_ref(),
            last_backup.as_ref(),
            state,
            &policies,
            &jobs,
            gaps.into_iter().flatten().collect(),
        ),
        backup_abilities: None,
        shell: None,
        created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
        per_thread_caches: None,
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(&object.metadata, state, copy),
        unmanaged: false,
        errors: Vec::new(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn assert_daily_unread(errors: &[ApiStatus]) {
        let [error] = errors else {
            panic!("{errors:?}")
        };
        let details = error.details.as_ref().unwrap();
        assert_eq!(
            (details.kind.as_str(), details.name.as_str()),
            ("BackupPolicy", "daily")
        );
        assert!(error.names_whole_object());
    }

    fn database(
        namespace: &str,
        object: &DynamicObject,
        policies: &[DynamicObject],
        jobs: &[DynamicObject],
    ) -> Database {
        super::database(namespace, object, policies, jobs).unwrap()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn backup_status(time: &str) -> Value {
        serde_json::json!({
            "binlogFilename": "binlog.000001", "binlogSize": 0, "dumpSize": 0, "elapsed": "1s",
            "gtidSet": "", "workDirUsage": 0, "sourceIndex": 0, "sourceUUID": "u", "time": time, "warnings": []
        })
    }

    fn cluster(status: &Value) -> DynamicObject {
        let mut status = status.clone();
        if let Some(fields) = status.as_object_mut() {
            fields.entry("currentPrimaryIndex").or_insert(0.into());
        }
        object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
            "metadata": {"name": "mysql", "namespace": "shop",
                         "annotations": {"zeabur.com/restored-from": "old",
                                         "zeabur.com/restored-time": "2026-10-20T03:00:00Z"}},
            "spec": {
                "replicas": 3,
                "backupPolicyName": "mysql-backups",
                "podTemplate": {"spec": {"containers": [
                    {"name": "mysqld", "image": "ghcr.io/cybozu-go/moco/mysql:8.4.10",
                     "resources": {"limits": {"memory": "1Gi"}}}]}},
                "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"}, "spec": {
                    "storageClassName": "local-path",
                    "resources": {"requests": {"storage": "5Gi"}}}}]
            },
            "status": status
        }))
    }

    #[test]
    fn a_copy_whose_restore_job_failed_says_so() {
        use crate::databases::RestoreStage;
        let copy = cluster(&serde_json::json!({}));
        let stage = |status: Value| {
            let job = object(serde_json::json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "moco-restore-mysql", "namespace": "shop"},
                "status": status
            }));
            let copy = database("shop", &copy, &[], &[job]);
            (copy.restored.unwrap().stage, copy.message)
        };
        assert_eq!(
            stage(serde_json::json!({"active": 1})).0,
            RestoreStage::Restoring
        );
        let (failed, message) = stage(serde_json::json!({
            "failed": 1, "conditions": [{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]
        }));
        assert_eq!(failed, RestoreStage::Failed);
        assert!(message.unwrap().contains("moco-restore-mysql"));
    }

    #[test]
    fn a_healthy_cluster_with_its_policy_and_backup_jobs() {
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "mysql-backups", "namespace": "shop"},
            "spec": {"schedule": "0 3 * * *", "jobConfig": {
                "serviceAccountName": "mysql-backup", "workVolume": {"emptyDir": {}},
                "envFrom": [{"secretRef": {"name": "mysql-backups-s3"}}],
                "bucketConfig": {"bucketName": "b", "endpointURL": "https://s3.example.com"}}}
        }));
        let job = |name: &str, owner: &str, status: Value| {
            object(serde_json::json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": name, "namespace": "shop", "ownerReferences": [
                    {"apiVersion": "batch/v1", "kind": "CronJob", "name": owner, "uid": "u",
                     "controller": true}]},
                "spec": {"template": {"spec": {"containers": [{"name": "backup", "args": [
                    "backup", "--threads=2", "--endpoint=https://s3.example.com", "b", "shop",
                    "mysql"]}]}}},
                "status": status
            }))
        };
        let jobs = [
            job(
                "moco-backup-mysql-1",
                "moco-backup-mysql",
                serde_json::json!({
                "startTime": "2026-10-20T03:00:00Z", "completionTime": "2026-10-20T03:02:00Z"}),
            ),
            job(
                "moco-backup-mysql-2",
                "moco-backup-mysql",
                serde_json::json!({
                "startTime": "2026-10-21T03:00:00Z", "completionTime": "2026-10-21T03:02:00Z"}),
            ),
            job(
                "moco-backup-mysql-3",
                "moco-backup-mysql",
                serde_json::json!({
                "startTime": "2026-10-22T03:00:00Z",
                "conditions": [{"type": "Failed", "status": "True", "message": "BackoffLimitExceeded"}]}),
            ),
            job("other", "moco-backup-other", serde_json::json!({})),
        ];
        let db = database(
            "shop",
            &cluster(&serde_json::json!({
                "conditions": [{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                               {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                               {"type": "Healthy", "status": "True", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
                "currentPrimaryIndex": 1, "syncedReplicas": 3,
                "backup": backup_status("2026-10-21T03:00:05Z")
            })),
            &[policy],
            &jobs,
        );
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.primary.as_deref(), Some("moco-mysql-1"));
        assert_eq!(db.version.as_deref(), Some("8.4.10"));
        assert_eq!(db.connection.host, "moco-mysql-primary.shop.svc");
        assert_eq!(db.app.as_ref().and_then(|a| a.database.as_deref()), None);
        let store = db.backups.store.unwrap();
        assert_eq!(store.destination.as_deref(), Some("s3://b/moco/shop/mysql"));
        assert_eq!(store.secret_name.as_deref(), Some("mysql-backups-s3"));
        assert_eq!(db.backups.schedules[0].cron, "0 3 * * *");
        let runs: Vec<_> = db
            .backups
            .runs
            .iter()
            .map(|r| (r.name.as_str(), r.outcome, r.restore_from.as_deref()))
            .collect();
        assert_eq!(
            runs,
            [
                ("moco-backup-mysql-3", Outcome::Failed, None),
                (
                    "moco-backup-mysql-2",
                    Outcome::Succeeded,
                    Some("2026-10-21T03:00:05Z")
                ),
                (
                    "moco-backup-mysql-1",
                    Outcome::Succeeded,
                    Some("2026-10-20T03:02:00Z")
                ),
            ]
        );
        assert_eq!(db.restored.unwrap().stage, databases::RestoreStage::Unknown);
    }

    #[test]
    fn conditions_decide_the_state() {
        let with = |conditions: Value| {
            database(
                "shop",
                &cluster(&serde_json::json!({"conditions": conditions, "syncedReplicas": 2})),
                &[],
                &[],
            )
            .state
        };
        assert_eq!(with(serde_json::json!([])), State::Progressing);
        assert_eq!(
            with(
                serde_json::json!([{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                    {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                    {"type": "Healthy", "status": "False", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}])
            ),
            State::Degraded
        );
        assert_eq!(
            with(
                serde_json::json!([{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                    {"type": "Available", "status": "False", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}])
            ),
            State::Failed
        );
        let mut changed = cluster(&serde_json::json!({
            "conditions": [{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Healthy", "status": "True", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
            "syncedReplicas": 3,
            "reconcileInfo": {"generation": 1}
        }));
        changed.metadata.generation = Some(2);
        assert_eq!(
            database("shop", &changed, &[], &[]).state,
            State::Progressing
        );
    }

    #[test]
    fn the_app_database_waits_for_its_setup_job() {
        let mut annotated = cluster(&serde_json::json!({
            "conditions": [{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Healthy", "status": "True", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
            "syncedReplicas": 3
        }));
        annotated.metadata.annotations = Some(
            [(APP_DATABASE, "app"), (APP_SECRET, "mysql-app")]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        );
        let setup = |conditions: Value| {
            object(serde_json::json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "mysql-app-setup", "namespace": "shop"},
                "status": {"conditions": conditions}
            }))
        };
        let with = |conditions: Value| database("shop", &annotated, &[], &[setup(conditions)]);
        assert_eq!(with(serde_json::json!([])).state, State::Progressing);
        let failed = with(serde_json::json!([{"type": "Failed", "status": "True"}]));
        assert_eq!(failed.state, State::Failed);
        assert!(failed.message.unwrap().contains("mysql-app-setup"));
        let done = with(serde_json::json!([{"type": "Complete", "status": "True"}]));
        assert_eq!(done.state, State::Ready);
        assert_eq!(done.connection.username.as_deref(), Some("app"));
        assert_eq!(done.connection.database.as_deref(), Some("app"));
        assert_eq!(done.connection.secret_name, "mysql-app");
        assert_eq!(done.connection.password_key, "password");
    }

    #[test]
    fn a_kept_policy_the_cluster_no_longer_names_is_paused() {
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "mysql-backups", "namespace": "shop",
                         "labels": {"zeabur.com/database": "mysql"}},
            "spec": {"schedule": "0 3 * * *", "jobConfig": {
                "serviceAccountName": "mysql-backup", "workVolume": {"emptyDir": {}},
                "envFrom": [{"secretRef": {"name": "mysql-backups-s3"}}],
                "bucketConfig": {"bucketName": "b"}}}
        }));
        let mut off = cluster(&serde_json::json!({}));
        if let Some(spec) = off.data.pointer_mut("/spec").and_then(Value::as_object_mut) {
            spec.remove("backupPolicyName");
        }
        let backups = database("shop", &off, &[policy], &[]).backups;
        let store = backups.store.unwrap();
        assert_eq!(store.name, "mysql-backups");
        assert_eq!(store.secret_name.as_deref(), Some("mysql-backups-s3"));
        assert!(!store.in_use);
        assert!(backups.schedules[0].paused);
    }

    #[test]
    fn the_last_backup_time_says_the_bucket_holds_a_backup_after_its_jobs_are_gone() {
        let backed_up =
            cluster(&serde_json::json!({"backup": backup_status("2026-09-01T03:00:00Z")}));
        assert!(database("shop", &backed_up, &[], &[]).backups.stored);
        let never = cluster(&serde_json::json!({}));
        assert!(!database("shop", &never, &[], &[]).backups.stored);
    }

    #[test]
    fn a_cluster_that_does_not_read_is_one_error_that_names_it() {
        let mut broken = cluster(&serde_json::json!({}));
        broken.data["spec"]["replicas"] = serde_json::json!("three");
        let mut bare = cluster(&serde_json::json!({}));
        bare.data["spec"] = Value::Null;
        let mut none = cluster(&serde_json::json!({}));
        none.data.as_object_mut().unwrap().remove("spec");
        for object in [broken, bare, none] {
            let error = super::database("shop", &object, &[], &[]).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("MySQLCluster", "mysql")
            );
        }
    }

    #[test]
    fn a_cluster_without_a_status_is_progressing() {
        let mut fresh = cluster(&serde_json::json!({}));
        fresh.data.as_object_mut().unwrap().remove("status");
        let db = database("shop", &fresh, &[], &[]);
        assert_eq!(
            (db.state, db.ready, db.primary),
            (State::Progressing, 0, None)
        );
    }

    #[test]
    fn a_policy_that_is_not_a_map_leaves_out_only_the_backups() {
        let mut named = cluster(&serde_json::json!({}));
        named.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "daily", "namespace": "shop"},
            "spec": "daily"
        }));
        let plain = database("shop", &named, &[], &[]);
        let db = database("shop", &named, &[policy], &[]);
        assert_eq!(db.state, plain.state);
        assert_eq!(db.connection.host, plain.connection.host);
        assert_eq!(db.errors, plain.errors);
        assert!(!db.backups.ready);
        assert_daily_unread(&db.backups.errors);
    }

    #[test]
    fn a_policy_without_a_spec_leaves_out_the_backups() {
        let mut named = cluster(&serde_json::json!({}));
        named.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "daily", "namespace": "shop"}
        }));
        let db = database("shop", &named, &[policy], &[]);
        assert_daily_unread(&db.backups.errors);
    }

    #[test]
    fn a_policy_field_of_another_shape_leaves_out_only_the_backups() {
        let mut broken = cluster(&serde_json::json!({}));
        broken.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "daily", "namespace": "shop"},
            "spec": {"schedule": 7}
        }));
        let db = database("shop", &broken, &[policy], &[]);
        assert_eq!(db.errors, []);
        assert!(!db.backups.ready);
        assert_daily_unread(&db.backups.errors);
    }

    #[test]
    fn extra_fields_and_a_new_condition_still_read() {
        let mut newer = cluster(&serde_json::json!({
            "conditions": [{"type": "Initialized", "status": "True", "reason": "R", "message": "",
                            "observedGeneration": 4, "futureField": 1},
                           {"type": "Available", "status": "True", "reason": "R", "message": ""},
                           {"type": "Healthy", "status": "True", "reason": "R", "message": ""},
                           {"type": "AConditionALaterReleaseAdds", "status": "Unknown",
                            "reason": "R", "message": ""}],
            "syncedReplicas": 3, "futureStatus": {"a": 1}
        }));
        newer.data["spec"]["futureSpec"] = serde_json::json!({"a": 1});
        newer.data["spec"]["podTemplate"]["spec"]["containers"][0]["futureContainer"] =
            serde_json::json!(true);
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "mysql-backups", "namespace": "shop"},
            "spec": {"schedule": "0 3 * * *", "futureSpec": 1, "jobConfig": {
                "serviceAccountName": "mysql-backup", "workVolume": {"emptyDir": {}},
                "bucketConfig": {"bucketName": "b", "backendType": "aNewBackend"}}}
        }));
        let db = database("shop", &newer, &[policy], &[]);
        assert_eq!(db.version.as_deref(), Some("8.4.10"));
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.backups.errors, []);
        assert_eq!(db.backups.schedules[0].cron, "0 3 * * *");
    }

    fn upstream(yaml: &str) -> DynamicObject {
        serde_saphyr::from_str(yaml).unwrap()
    }

    #[test]
    fn the_examples_of_the_pinned_release_read() {
        let mut cluster = upstream(include_str!(
            "../fixtures/upstream/moco-v0.37.0/mysqlcluster.yaml"
        ));
        let policy = upstream(include_str!(
            "../fixtures/upstream/moco-v0.37.0/backuppolicy.yaml"
        ));
        cluster.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let db = database("default", &cluster, &[policy], &[]);
        assert_eq!(db.members, 3);
        assert_eq!(db.version.as_deref(), Some("8.4.10"));
        assert_eq!(db.storage.as_deref(), Some("1Gi"));
        assert!(db.resources.is_some());
        assert_eq!(db.backups.errors, []);
        assert_eq!(db.backups.schedules[0].cron, "@daily");
        let store = db.backups.store.unwrap();
        assert_eq!(
            store.destination.as_deref(),
            Some("s3://moco/moco/default/test")
        );
        assert_eq!(
            store.endpoint.as_deref(),
            Some("http://minio.default.svc:9000")
        );
    }

    #[test]
    fn another_clusters_unreadable_policy_does_not_hide_this_one() {
        let other = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "theirs", "namespace": "shop",
                         "labels": {"zeabur.com/database": "other"}},
            "spec": {}
        }));
        let db = super::database("shop", &cluster(&serde_json::json!({})), &[other], &[]);
        assert!(db.is_ok());
    }

    #[test]
    fn readiness_follows_the_conditions_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(
                serde_json::json!({"syncedReplicas": 3}),
                conditions.as_ref(),
            );
            let db = database("shop", &cluster(&status), &[], &[]);
            assert_eq!(db.readiness.map(|r| (r.status, r.reason)), Some(readiness));
            assert_eq!(db.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }
}
