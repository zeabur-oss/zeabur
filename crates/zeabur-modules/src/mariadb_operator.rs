//! mariadb-operator: MariaDB servers from `MariaDB` objects, and their logical backups to S3
//! [mdb-api].
//!
//! # As a database
//!
//! A `MariaDB` runs the StatefulSet of its name, whose pods the operator labels with
//! `app.kubernetes.io/name: mariadb` and `app.kubernetes.io/instance: <name>`. Clients connect
//! through the Service of its name on `spec.port` (3306), or `<name>-primary` with replication.
//! Each member keeps its data in the claim `storage-<name>-<n>`. The `Ready` condition says how
//! it is, read by the kstatus generic rule [kstatus-generic], and `status.currentPrimary` names
//! the primary. `spec.database`, `spec.username` and `spec.passwordSecretKeyRef` make the user
//! services connect as [mdb-api].
//!
//! # Backups
//!
//! A `Backup` names the server (`spec.mariaDbRef`), the bucket (`spec.storage.s3`), and how long
//! to keep backups (`spec.maxRetention`). With `spec.schedule` the operator runs it as a CronJob
//! of the same name; without, as one Job. Each Job is one backup. A new `MariaDB` restores one
//! with `spec.bootstrapFrom`: the closest backup at or before `targetRecoveryTime`
//! [mdb-backup]. It names the bucket and not the scheduled `Backup`, which counts as complete
//! when its last run ends [mdb-complete]. The active `Backup` says where backups go now. Where one
//! went is in the arguments of its Job, `--s3-bucket` and the others [mdb-command].
//!
//! A failed Job also counts as complete [mdb-complete]. `reconcileRestore` deletes the
//! `Restore` and sets `BackupRestored=True` even then [mdb-restore]. A ready copy may be empty.
//! Keep `bootstrapFrom`: a separate `Restore` runs again if its Job is deleted, overwriting new
//! data.
//!
//! In 26.10.2 the [Restore][mdb-key] and [its Job][mdb-batch] are both named `<MariaDB>-restore`.
//! The Job has only a backoff limit [mdb-job]. Its `BackoffLimitExceeded` warning stays for about
//! an hour. Only a later second than the database's creation counts, since names can be reused.
//!
//! [mdb-key]: https://github.com/mariadb-operator/mariadb-operator/blob/26.10.2/api/v1alpha1/mariadb_keys.go#L170
//! [mdb-batch]: https://github.com/mariadb-operator/mariadb-operator/blob/26.10.2/pkg/controller/batch/controller.go#L132-L142
//! [mdb-job]: https://github.com/mariadb-operator/mariadb-operator/blob/26.10.2/pkg/builder/batch_builder.go#L435-L439
//! [mdb-restore]: https://github.com/mariadb-operator/mariadb-operator/blob/26.10.2/internal/controller/mariadb_controller.go#L532-L547
//! [mdb-api]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/docs/api_reference.md
//! [mdb-backup]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/docs/logical_backup.md
//! [mdb-command]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/pkg/command/backup.go
//! [mdb-complete]: https://github.com/mariadb-operator/mariadb-operator/blob/26.10.2/pkg/condition/complete.go#L57-L66
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;
pub mod writes;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::events::v1::Event;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::Status as ApiStatus;
use zeabur_model::readiness::{self, Condition, GenericStatus, Readiness, Reason, Status};

use self::crd::{Backup, ConditionStatus, MariaDB, MariaDbSpec, S3};
use crate::backups::{Location, Recorded, Run, Schedule, Target, TargetKind, stored_and_newest};
use crate::databases::{
    self, AppUser, Backups, Connection, Database, DatabaseRead, Details, Engine, Objects, Overview,
    RestoreStage, State, Store,
};
use crate::{Module, NotReadable, Read, filled, try_parsed};

/// The `apiVersion` of mariadb-operator's kinds, named in a gap.
const VERSION: &str = "k8s.mariadb.com/v1alpha1";

/// The module.
pub static MODULE: Module = Module {
    id: "mariadb-operator",
    component: Some("mariadb-operator"),
    capability: "mariadb",
    reads: &[SERVERS, BACKUPS],
    http: &[],
};

/// `k8s.mariadb.com/v1alpha1` `MariaDB`, in the project's namespace.
pub const SERVERS: Read = Read {
    group: "k8s.mariadb.com",
    version: "v1alpha1",
    resource: "mariadbs",
    kind: "MariaDB",
};

/// `k8s.mariadb.com/v1alpha1` `Backup`, in the project's namespace.
pub const BACKUPS: Read = Read {
    group: "k8s.mariadb.com",
    version: "v1alpha1",
    resource: "backups",
    kind: "Backup",
};

/// `k8s.mariadb.com/v1alpha1` `Restore`, in the project's namespace.
pub const RESTORES: Read = Read {
    group: "k8s.mariadb.com",
    version: "v1alpha1",
    resource: "restores",
    kind: "Restore",
};

/// `k8s.mariadb.com/v1alpha1` `SqlJob`, in the project's namespace.
pub const SQL_JOBS: Read = Read {
    group: "k8s.mariadb.com",
    version: "v1alpha1",
    resource: "sqljobs",
    kind: "SqlJob",
};

/// The state of a `MariaDB`: paused while `spec.suspend` holds, else by the kstatus generic rule
/// over its conditions [kstatus-generic]. mariadb-operator sets `Ready`, so a `MariaDB` without
/// it, or with no status at all, is not reconciled yet: it is progressing.
/// The kstatus readiness of a `MariaDB`, by the generic rule.
fn readiness_of(server: &MariaDB) -> Readiness {
    let status = GenericStatus {
        observed_generation: None,
        conditions: server
            .status
            .iter()
            .flat_map(|s| &s.conditions)
            .map(|c| Condition {
                type_: c.kind.clone(),
                status: c.status.as_str().to_owned(),
                reason: c.reason.clone(),
                message: c.message.clone(),
                ..Condition::default()
            })
            .collect(),
    };
    readiness::generic(&server.metadata, &status).readiness
}

fn state(server: &MariaDB) -> State {
    if server.spec.suspend == Some(true) {
        return State::Paused;
    }
    let readiness = readiness_of(server);
    match readiness.status {
        Status::Failed => State::Failed,
        Status::Current if readiness.reason == Reason::Ready => State::Ready,
        Status::InProgress | Status::Current => State::Progressing,
    }
}

impl Backups {
    /// The current MariaDB storage, including the keys and CA, for a backup or restore.
    #[must_use]
    pub fn mariadb_s3(&self) -> Option<&S3> {
        self.mariadb
            .get(&self.store.as_ref()?.name)?
            .storage
            .s3
            .as_ref()
    }
}

/// The bucket and the folder in it.
fn destination(bucket: &str, prefix: Option<&str>) -> String {
    prefix.map_or_else(
        || format!("s3://{bucket}"),
        |prefix| format!("s3://{bucket}/{prefix}"),
    )
}

/// The address of the S3 host.
fn endpoint(host: &str, tls: bool) -> String {
    format!("{}://{host}", if tls { "https" } else { "http" })
}

/// Where a backup Job with this command line writes.
fn place(line: &[&str]) -> Option<(Location, Option<Recorded>)> {
    let value = |option: &str| {
        let at = line.iter().position(|word| *word == option)?;
        line.get(at + 1).copied().filter(|value| !value.is_empty())
    };
    let location = Location {
        destination: destination(value("--s3-bucket")?, value("--s3-prefix")),
        endpoint: value("--s3-endpoint").map(|host| endpoint(host, line.contains(&"--s3-tls"))),
    };
    let region = value("--s3-region").map(|region| Recorded::Region(region.to_owned()));
    Some((location, region))
}

/// The store a `Backup` writes to.
fn store_of(backup: &Backup, s3: &S3) -> Store {
    Store {
        name: backup.metadata.name.clone().unwrap_or_default(),
        destination: filled(Some(&s3.bucket))
            .map(|bucket| destination(&bucket, filled(s3.prefix.as_ref()).as_deref())),
        endpoint: filled(Some(&s3.endpoint)).map(|host| {
            let tls = s3.tls.as_ref().and_then(|t| t.enabled) == Some(true);
            endpoint(&host, tls)
        }),
        secret_name: s3
            .secret_access_key_secret_key_ref
            .as_ref()
            .and_then(|r| filled(r.name.as_ref())),
        region: filled(s3.region.as_ref()),
        retention: filled(backup.spec.max_retention.as_ref()),
        in_use: backup
            .spec
            .schedule
            .as_ref()
            .is_none_or(|schedule| schedule.suspend != Some(true)),
    }
}

/// The backups of the server `name`. `owners` names every `Backup` of it, also one that does not
/// read, whose Jobs are still its backups.
fn backups_of(
    namespace: &str,
    name: &str,
    state: State,
    backups: Vec<Backup>,
    owners: &[String],
    jobs: &[Job],
    errors: Vec<ApiStatus>,
) -> Backups {
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
        engine: Some(Engine::Mariadb),
    };
    // A move leaves the earlier schedules paused. Their Jobs still name their original place.
    let kept = backups.iter().max_by_key(|b| {
        let schedule = b.spec.schedule.as_ref();
        let meta = &b.metadata;
        (
            schedule.is_some(),
            schedule.is_some_and(|s| s.suspend != Some(true)),
            databases::last_write(meta).or_else(|| meta.creation_timestamp.as_ref().map(|t| t.0)),
            meta.name.as_deref(),
        )
    });
    let mut schedules: Vec<_> = backups
        .iter()
        .filter_map(|b| {
            let schedule = b.spec.schedule.as_ref()?;
            if schedule.suspend == Some(true) && kept?.metadata.name != b.metadata.name {
                return None;
            }
            Some(Schedule {
                name: format!("{namespace}/{}", b.metadata.name.as_ref()?),
                created_at: b.metadata.creation_timestamp.as_ref().map(|t| t.0),
                provider: MODULE.id.to_owned(),
                cron: filled(Some(&schedule.cron))?,
                paused: schedule.suspend == Some(true),
                time_zone: filled(b.spec.time_zone.as_ref()),
                targets: vec![target.clone()],
                ..Schedule::default()
            })
        })
        .collect();
    let store = kept.and_then(|b| Some(store_of(b, b.spec.storage.s3.as_ref()?)));
    let endpoints = backups
        .iter()
        .filter_map(|b| Some(store_of(b, b.spec.storage.s3.as_ref()?).endpoint))
        .collect();
    let mariadb = backups
        .into_iter()
        .filter(|b| {
            b.spec.schedule.is_some()
                || store
                    .as_ref()
                    .is_some_and(|s| Some(&s.name) == b.metadata.name.as_ref())
        })
        .filter_map(|b| Some((b.metadata.name?, b.spec)))
        .collect();
    let mut runs = databases::job_runs(MODULE.id, &target, jobs, owners, &mut schedules, place);
    for run in &mut runs {
        run.check_place();
    }
    let stored = runs.iter().any(Run::stored);
    stored_and_newest(&mut runs, 20);
    Backups {
        ready: errors.is_empty()
            && store.as_ref().is_some_and(|s| s.in_use)
            && state == State::Ready,
        endpoints,
        store,
        mariadb,
        schedules,
        runs,
        stored,
        errors,
        ..Backups::default()
    }
}

/// How to connect, and the app user when the server names one.
fn connection(namespace: &str, name: &str, spec: &MariaDbSpec) -> (Connection, Option<AppUser>) {
    let replication = spec.replication.and_then(|r| r.enabled) == Some(true);
    let service = if replication {
        format!("{name}-primary")
    } else {
        name.to_owned()
    };
    let password = spec.password_secret_key_ref.as_ref();
    let password_secret = password.and_then(|r| filled(r.name.as_ref()));
    let password_key = password
        .and_then(|r| filled(r.key.as_ref()))
        .unwrap_or_else(|| "password".to_owned());
    let database = filled(spec.database.as_ref());
    let username = filled(spec.username.as_ref());
    let app = match (&username, &password_secret) {
        (Some(user), Some(secret)) => Some(AppUser {
            username: user.clone(),
            database: database.clone(),
            secret_name: secret.clone(),
            password_key: password_key.clone(),
        }),
        _ => None,
    };
    let connection = Connection {
        host: format!("{service}.{namespace}.svc"),
        port: spec
            .port
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(3306),
        database,
        username,
        secret_name: password_secret
            .or_else(|| {
                spec.root_password_secret_key_ref
                    .as_ref()
                    .and_then(|r| filled(r.name.as_ref()))
            })
            .unwrap_or_else(|| format!("{name}-root")),
        username_key: None,
        password_key,
        options: None,
    };
    (connection, app)
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "reads the server's own backups and jobs from generic lists"
)]
fn read_backups(
    namespace: &str,
    name: &str,
    state: State,
    backups: &[DynamicObject],
    jobs: &[Job],
) -> Backups {
    // Only this server's own backups, so another server's unreadable one does not hide this one.
    let mut readable = Vec::new();
    let mut owners = Vec::new();
    let mut errors = Vec::new();
    for object in backups.iter().filter(|b| {
        b.data
            .pointer("/spec/mariaDbRef/name")
            .and_then(serde_json::Value::as_str)
            == Some(name)
    }) {
        let backup = object.metadata.name.clone().unwrap_or_default();
        match try_parsed::<Backup>(object) {
            Ok(read) => readable.push(read),
            Err(error) => errors.push(ApiStatus::invalid_field(
                VERSION,
                "Backup",
                &backup,
                "",
                &error.error,
            )),
        }
        owners.push(backup);
    }
    backups_of(namespace, name, state, readable, &owners, jobs, errors)
}

/// One `MariaDB` as a database, with its `Backup`s and its backup Jobs.
///
/// A `Backup` of it that does not read is a gap of the backups, named in `Backups::errors`: what
/// backups can do is not known, and the server still shows.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named. A backup that does not read can still say whose it is.
///
/// # Errors
///
/// When the `MariaDB` or one of the project's Jobs does not read as its kind.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    with: &Objects,
) -> Result<DatabaseRead, NotReadable> {
    let server = try_parsed::<MariaDB>(object)?;
    let spec = &server.spec;
    let name = object.metadata.name.clone().unwrap_or_default();
    let jobs = with.jobs()?;
    let (copy, failure) =
        databases::restore_job(jobs, &format!("{name}-restore"), &object.metadata);
    let members = spec.replicas.unwrap_or(1);
    let state = state(&server);
    let ready = if state == State::Ready { members } else { 0 };
    let status = server.status.as_ref();
    let condition = status.and_then(|s| s.conditions.iter().find(|c| c.kind == "Ready"));
    let (connection, app) = connection(namespace, &name, spec);
    let image = filled(spec.image.as_ref());
    Ok(DatabaseRead {
        overview: Overview {
            state,
            members,
            ready,
            primary: status.and_then(|s| filled(s.current_primary.as_ref())),
            version: image
                .as_deref()
                .and_then(databases::tag)
                .map(str::to_owned)
                .or_else(|| status.and_then(|s| filled(s.default_version.as_ref()))),
            storage: spec
                .storage
                .as_ref()
                .and_then(|s| s.size.as_ref())
                .and_then(databases::quantity),
            storage_class: spec
                .storage
                .as_ref()
                .and_then(|s| filled(s.storage_class_name.as_ref())),
            connection,
            app,
        },
        details: Details {
            readiness: Some(readiness_of(&server)),
            phase: condition.and_then(|c| c.reason.clone()),
            message: failure.or_else(|| {
                condition
                    .filter(|c| c.status != ConditionStatus::True)
                    .and_then(|c| filled(c.message.as_ref()))
            }),
            image,
            resources: spec.resources.clone(),
            restored: databases::restored(&object.metadata, state, copy),
            ..Details::default()
        },
        backups: read_backups(namespace, &name, state, with.of(&BACKUPS), jobs),
    })
}

/// Failures the restore Job can report.
pub const RESTORE_FAILURES: &str = "regarding.kind=Job,reason=BackoffLimitExceeded,type=Warning";

/// Only an unconfirmed MariaDB copy needs its Job's events.
#[must_use]
pub fn needs_restore_events(database: &Database) -> bool {
    database.id.engine == Engine::Mariadb
        && database
            .details
            .restored
            .as_ref()
            .is_some_and(|copy| copy.stage == RestoreStage::Unknown)
}

/// Apply the warnings selected by [`RESTORE_FAILURES`] to an unconfirmed copy.
pub fn check_restore(database: &mut Database, events: &[Event]) {
    let Some(created) = database.created_at else {
        return;
    };
    let job = format!("{}-restore", database.id.name);
    if let Some(copy) = &mut database.details.restored
        && events.iter().any(|event| {
            event.regarding.as_ref().and_then(|r| r.name.as_ref()) == Some(&job)
                && zeabur_kube::port::last_seen(event)
                    .is_some_and(|at| at.as_second() > created.as_second())
        })
    {
        copy.stage = RestoreStage::Failed;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn database(
        namespace: &str,
        object: &DynamicObject,
        backups: &[DynamicObject],
        jobs: &[DynamicObject],
    ) -> Database {
        crate::cases::database(
            &SERVERS,
            namespace,
            object,
            &[(BACKUPS, backups), (databases::JOBS, jobs)],
        )
    }
    use crate::backups::Outcome;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_ready_server_with_a_scheduled_backup_and_its_jobs() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"image": "docker-registry1.mariadb.com/library/mariadb:11.8.3",
                     "database": "app", "username": "app",
                     "passwordSecretKeyRef": {"name": "maria-app", "key": "password"},
                     "storage": {"size": "5Gi", "storageClassName": "local-path"}},
            "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "StatefulSetReady", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
                       "currentPrimary": "maria-0"}
        }));
        let backup = |name: &str, schedule: Option<&str>| {
            let mut spec = serde_json::json!({"mariaDbRef": {"name": "maria"},
                "maxRetention": "168h",
                "storage": {"s3": {"bucket": "b", "prefix": "maria", "endpoint": "s3.example.com",
                    "region": "auto", "tls": {"enabled": true},
                    "secretAccessKeySecretKeyRef": {"name": "maria-backups-s3", "key": "k"}}}});
            if let Some(cron) = schedule {
                spec["schedule"] = serde_json::json!({"cron": cron});
            }
            object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "shop"}, "spec": spec
            }))
        };
        let job = |name: &str, owner: &str| {
            object(serde_json::json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": name, "namespace": "shop", "ownerReferences": [
                    {"apiVersion": "x", "kind": "CronJob", "name": owner, "uid": "u", "controller": true}]},
                "spec": {"template": {"spec": {
                    "initContainers": [{"name": "mariadb", "command": ["bash", "-c"], "args": ["mariadb-dump"]}],
                    "containers": [{"name": "mariadb-operator", "args": ["backup", "--path", "/backup",
                        "--s3", "--s3-bucket", "b", "--s3-endpoint", "s3.example.com",
                        "--s3-region", "auto", "--s3-tls", "--s3-prefix", "maria"]}]}}},
                "status": {"startTime": "2026-10-20T03:00:00Z", "completionTime": "2026-10-20T03:01:00Z"}
            }))
        };
        let db = database(
            "shop",
            &server,
            &[
                backup("maria-20261021", None),
                backup("maria-scheduled", Some("0 3 * * *")),
            ],
            &[
                job("maria-scheduled-1", "maria-scheduled"),
                job("maria-20261021", "maria-20261021"),
                job("other-1", "other"),
            ],
        );
        assert_eq!((db.overview.state, db.overview.ready), (State::Ready, 1));
        assert_eq!(db.overview.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.overview.connection.host, "maria.shop.svc");
        assert_eq!(db.overview.connection.secret_name, "maria-app");
        let store = db.backups.store.unwrap();
        assert_eq!(store.name, "maria-scheduled");
        assert_eq!(store.destination.as_deref(), Some("s3://b/maria"));
        assert_eq!(store.retention.as_deref(), Some("168h"));
        assert_eq!(store.endpoint.as_deref(), Some("https://s3.example.com"));
        assert_eq!(store.region.as_deref(), Some("auto"));
        assert_eq!(db.backups.schedules.len(), 1);
        assert_eq!(db.backups.runs.len(), 2);
        assert_eq!(db.backups.runs[0].outcome, Outcome::Succeeded);
        assert_eq!(
            db.backups.runs[0].restore_from.as_deref(),
            Some("2026-10-20T03:01:00Z")
        );
    }

    #[test]
    fn a_live_restore_job_can_fail_before_its_event_arrives() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind":"MariaDB",
            "metadata":{"name":"copy","annotations":{"zeabur.com/restored-from":"maria"}},
            "spec":{"storage":{"size":"5Gi"}},
            "status":{"conditions":[{"type":"Ready","status":"True"}]}
        }));
        let job = object(serde_json::json!({
            "apiVersion":"batch/v1","kind":"Job","metadata":{"name":"copy-restore"},
            "status":{"conditions":[{"type":"Failed","status":"True","reason":"BackoffLimitExceeded"}]}
        }));
        let db = database("shop", &server, &[], &[job]);
        assert_eq!(db.details.restored.unwrap().stage, RestoreStage::Failed);
        assert!(db.details.message.unwrap().contains("BackoffLimitExceeded"));
    }

    #[test]
    fn even_backup_restored_true_cannot_confirm_the_data() {
        use crate::databases::RestoreStage;
        let stage = |condition: Value| {
            let server = object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "copy", "annotations": {"zeabur.com/restored-from": "maria"}},
                "spec": {"storage": {"size": "5Gi"}},
                "status": {"conditions": [condition, {"type":"BackupRestored","status":"True"}]}
            }));
            database("shop", &server, &[], &[])
                .details
                .restored
                .unwrap()
                .stage
        };
        assert_eq!(
            stage(serde_json::json!({"type":"Ready","status":"False"})),
            RestoreStage::Restoring
        );
        assert_eq!(
            stage(serde_json::json!({"type":"Stalled","status":"True"})),
            RestoreStage::Failed
        );
        assert_eq!(
            stage(serde_json::json!({"type":"Ready","status":"True"})),
            RestoreStage::Unknown
        );
    }

    #[test]
    fn the_live_schedule_wins_then_the_last_paused_one_even_after_a_status_write() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria"}, "spec": {"storage": {"size": "5Gi"}}
        }));
        let schedule = |name: &str, paused: bool, time: &str| {
            object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
                "metadata": {"name": name, "managedFields": [{"time": time},
                    {"time": "2026-10-23T00:00:00Z", "subresource":"status"}]},
                "spec": {"mariaDbRef":{"name":"maria"}, "schedule":{"cron":"0 3 * * *","suspend":paused},
                         "storage":{"s3":{"bucket":name,"endpoint":"s3.test"}}}
            }))
        };
        for paused in [false, true] {
            let a = schedule("maria-scheduled", true, "2026-10-21T00:00:00Z");
            let b = schedule(
                "maria-12345678",
                paused,
                if paused {
                    "2026-10-22T00:00:00Z"
                } else {
                    "2026-10-20T00:00:00Z"
                },
            );
            let db = database("shop", &server, &[a, b], &[]);
            let store = db.backups.store.unwrap();
            assert_eq!(store.name, "maria-12345678");
            assert_eq!(store.in_use, !paused);
            assert_eq!(db.backups.schedules.len(), 1);
            assert_eq!(db.backups.schedules[0].paused, paused);
        }
    }

    #[test]
    fn a_suspended_schedule_leaves_the_store_out_of_use() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"image": "mariadb:11.8.3"},
            "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "Ready", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}]}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
            "metadata": {"name": "maria-scheduled", "namespace": "shop"},
            "spec": {"mariaDbRef": {"name": "maria"},
                     "schedule": {"cron": "0 3 * * *", "suspend": true},
                     "storage": {"s3": {"bucket": "b", "prefix": "maria", "endpoint": "s3.example.com"}}}
        }));
        let db = database("shop", &server, &[backup], &[]);
        let store = db.backups.store.unwrap();
        assert_eq!(store.destination.as_deref(), Some("s3://b/maria"));
        assert!(!store.in_use);
        assert!(!db.backups.ready);
        assert!(db.backups.schedules[0].paused);
    }

    #[test]
    fn replication_connects_to_the_primary_service() {
        let db = database(
            "shop",
            &object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "maria", "namespace": "shop"},
                "spec": {"replicas": 3, "replication": {"enabled": true}},
                "status": {"conditions": [{"type": "Ready", "status": "False", "reason": "Initializing", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}]}
            })),
            &[],
            &[],
        );
        assert_eq!(db.overview.state, State::Progressing);
        assert_eq!(db.details.phase.as_deref(), Some("Initializing"));
        assert_eq!(db.overview.connection.host, "maria-primary.shop.svc");
        assert_eq!(db.overview.app, None);
    }

    #[test]
    fn a_backup_that_does_not_read_is_a_gap_of_the_backups_and_its_jobs_still_show() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"image": "mariadb:11.8.3", "username": "app"}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"mariaDbRef": {"name": "maria"}, "schedule": "0 3 * * *"}
        }));
        let job = object(serde_json::json!({
            "apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "nightly-1", "namespace": "shop", "ownerReferences": [
                {"apiVersion": "batch/v1", "kind": "CronJob", "name": "nightly", "uid": "u",
                 "controller": true}]},
            "status": {"startTime": "2026-10-20T03:00:00Z", "completionTime": "2026-10-20T03:01:00Z"}
        }));
        let db = database("shop", &server, &[backup], &[job]);
        assert_eq!(db.overview.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.id.errors, []);
        assert!(!db.backups.ready);
        assert_eq!(db.backups.store, None);
        assert_eq!(db.backups.runs.len(), 1);
        assert_eq!(db.backups.errors.len(), 1);
        let error = &db.backups.errors[0];
        let details = error.details.as_ref().unwrap();
        assert_eq!(
            (details.kind.as_str(), details.name.as_str()),
            ("Backup", "nightly")
        );
        assert_eq!(details.group, "k8s.mariadb.com");
        assert!(error.names_whole_object());
    }

    #[test]
    fn a_server_that_does_not_read_is_one_error_that_names_it() {
        for spec in [serde_json::json!({"port": "3306"}), Value::Null] {
            let server = object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "maria", "namespace": "shop"},
                "spec": spec
            }));
            let error = super::database("shop", &server, &Objects::default()).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("MariaDB", "maria")
            );
        }
    }

    #[test]
    fn a_job_that_does_not_read_is_the_error_of_each_server() {
        let mut with = Objects::default();
        let job = object(serde_json::json!({
            "apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "nightly-1", "namespace": "shop"},
            "spec": {"backoffLimit": "six"}
        }));
        with.insert(databases::JOBS, vec![job]);
        for name in ["one", "two"] {
            let server = object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": name, "namespace": "shop"}, "spec": {}
            }));
            let error = super::database("shop", &server, &with).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("Job", "nightly-1")
            );
        }
    }

    #[test]
    fn a_server_without_a_status_or_a_ready_condition_is_progressing() {
        let server = |status: Option<Value>| {
            let mut server = serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "maria", "namespace": "shop"}, "spec": {}
            });
            if let Some(status) = status {
                server["status"] = status;
            }
            object(server)
        };
        let none = database("shop", &server(None), &[], &[]);
        assert_eq!(
            (none.overview.state, none.overview.ready, none.details.phase),
            (State::Progressing, 0, None)
        );
        assert_eq!(none.overview.connection.host, "maria.shop.svc");
        let empty = database("shop", &server(Some(serde_json::json!({}))), &[], &[]);
        assert_eq!(empty.overview.state, State::Progressing);
    }

    #[test]
    fn extra_fields_and_a_new_condition_still_read() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"image": "mariadb:11.8.3", "futureSpec": {"a": 1},
                     "storage": {"size": "5Gi", "futureStorage": true}},
            "status": {"conditions": [
                           {"type": "Ready", "status": "True", "reason": "R", "message": "",
                            "futureField": 1},
                           {"type": "AConditionALaterReleaseAdds", "status": "Unknown"}],
                       "futureStatus": 1}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"mariaDbRef": {"name": "maria", "futureRef": 1},
                     "compression": "aNewCompression",
                     "storage": {"s3": {"bucket": "b", "endpoint": "s3.example.com",
                                        "futureS3": true}}}
        }));
        let db = database("shop", &server, &[backup], &[]);
        assert_eq!(db.overview.state, State::Ready);
        assert_eq!(db.overview.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.overview.storage.as_deref(), Some("5Gi"));
        assert_eq!(db.backups.errors, []);
        assert_eq!(
            db.backups.store.and_then(|s| s.destination).as_deref(),
            Some("s3://b")
        );
    }

    fn upstream(yaml: &str) -> DynamicObject {
        serde_saphyr::from_str(yaml).unwrap()
    }

    #[test]
    fn the_examples_of_the_pinned_release_read() {
        let server = upstream(include_str!(
            "../fixtures/upstream/mariadb-operator-26.10.2/mariadb.yaml"
        ));
        let backup = upstream(include_str!(
            "../fixtures/upstream/mariadb-operator-26.10.2/backup_scheduled.yaml"
        ));
        let db = database("shop", &server, &[backup], &[]);
        assert_eq!(db.overview.storage.as_deref(), Some("1Gi"));
        assert_eq!(db.overview.connection.port, 3306);
        assert_eq!(db.overview.connection.secret_name, "mariadb-password");
        assert_eq!(
            db.overview.app.as_ref().and_then(|a| a.database.as_deref()),
            Some("mariadb")
        );
        assert_eq!(db.backups.errors, []);
        assert_eq!(db.backups.schedules[0].cron, "*/1 * * * *");
        let store = db.backups.store.unwrap();
        assert_eq!(store.destination.as_deref(), Some("s3://backups"));
        assert_eq!(
            store.endpoint.as_deref(),
            Some("https://minio.minio.svc.cluster.local:9000")
        );
        assert_eq!(store.retention.as_deref(), Some("720h"));
    }

    #[test]
    fn another_servers_unreadable_backup_does_not_hide_this_one() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"}, "spec": {}
        }));
        let other = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
            "metadata": {"name": "theirs", "namespace": "shop"},
            "spec": {"mariaDbRef": {"name": "other"}}
        }));
        let db = database("shop", &server, &[other], &[]);
        assert_eq!(db.backups.errors, []);
    }

    #[test]
    fn readiness_follows_the_conditions_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(
                serde_json::json!({"currentPrimary": "maria-0"}),
                conditions.as_ref(),
            );
            let server = object(serde_json::json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "maria", "namespace": "shop"},
                "spec": {"storage": {"size": "5Gi"}},
                "status": status
            }));
            let db = database("shop", &server, &[], &[]);
            assert_eq!(
                db.details.readiness.map(|r| (r.status, r.reason)),
                Some(readiness)
            );
            assert_eq!(db.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }
}
