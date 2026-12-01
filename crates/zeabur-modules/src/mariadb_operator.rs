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
//! [mdb-backup].
//!
//!
//! After generating, `BTreeMap<String, IntOrString>` is replaced with `BTreeMap<String, Quantity>`
//! (and `pub use crate::Quantity;` added to the generated `prelude`), because the integer of
//! `IntOrString` is 32 bits and a quantity is not.
//!
//! [mdb-api]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/docs/api_reference.md
//! [mdb-backup]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/docs/logical_backup.md
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;

use k8s_openapi::api::batch::v1::Job;
use zeabur_kube::DynamicObject;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};

use self::crd::backups::{Backup, BackupStorageS3};
use self::crd::mariadbs::{MariaDb, MariaDbStatusConditionsStatus};
use crate::backups::{Run, Schedule, Target, TargetKind, newest};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State, Store};
use crate::{Module, NotReadable, Read, filled, try_parsed, wire_name};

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

/// The state of a `MariaDB`: paused while `spec.suspend` holds, else by the kstatus generic rule
/// over its conditions [kstatus-generic].
fn state(server: &MariaDb) -> State {
    if server.spec.suspend == Some(true) {
        return State::Paused;
    }
    let status = GenericStatus {
        observed_generation: None,
        conditions: server
            .status
            .iter()
            .flat_map(|s| s.conditions.iter().flatten())
            .map(|c| Condition {
                type_: c.r#type.clone(),
                status: wire_name(&c.status).unwrap_or_default(),
                reason: Some(c.reason.clone()),
                message: Some(c.message.clone()),
            })
            .collect(),
    };
    let readiness = readiness::generic(&server.metadata, &status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => State::Ready,
        Status::Current => State::Unknown,
    }
}

fn backups_of(
    namespace: &str,
    name: &str,
    state: State,
    backups: &[Backup],
    jobs: &[Job],
) -> Backups {
    let mine: Vec<&Backup> = backups
        .iter()
        .filter(|b| b.spec.maria_db_ref.name.as_deref() == Some(name))
        .collect();
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
    };
    let mut schedules: Vec<Schedule> = mine
        .iter()
        .filter_map(|b| {
            let schedule = b.spec.schedule.as_ref()?;
            Some(Schedule {
                name: format!(
                    "{namespace}/{}",
                    b.metadata.name.as_deref().unwrap_or_default()
                ),
                provider: MODULE.id.to_owned(),
                cron: filled(Some(&schedule.cron))?,
                paused: schedule.suspend == Some(true),
                targets: vec![target.clone()],
                note: None,
                ..Schedule::default()
            })
        })
        .collect();
    schedules.sort_by(|a, b| a.name.cmp(&b.name));
    let store_of = |b: &Backup, s3: &BackupStorageS3| Store {
        name: b.metadata.name.clone().unwrap_or_default(),
        destination: filled(Some(&s3.bucket)).map(|bucket| {
            filled(s3.prefix.as_ref()).map_or_else(
                || format!("s3://{bucket}"),
                |prefix| format!("s3://{bucket}/{prefix}"),
            )
        }),
        endpoint: filled(Some(&s3.endpoint)).map(|host| {
            let tls = s3.tls.as_ref().and_then(|t| t.enabled) == Some(true);
            format!("{}://{host}", if tls { "https" } else { "http" })
        }),
        secret: s3
            .secret_access_key_secret_key_ref
            .as_ref()
            .and_then(|r| filled(r.name.as_ref())),
        region: filled(s3.region.as_ref()),
        retention: filled(b.spec.max_retention.as_ref()),
        in_use: b.spec.schedule.as_ref().and_then(|s| s.suspend) != Some(true),
    };
    let with_s3: Vec<(&Backup, &BackupStorageS3)> = mine
        .iter()
        .filter_map(|b| Some((*b, b.spec.storage.s3.as_ref()?)))
        .collect();
    let store = mine
        .iter()
        .find(|b| b.spec.schedule.is_some())
        .or_else(|| mine.first())
        .and_then(|b| Some(store_of(b, b.spec.storage.s3.as_ref()?)));
    let endpoints = with_s3
        .iter()
        .map(|(b, s3)| store_of(b, s3).endpoint)
        .collect();
    let owners: Vec<String> = mine
        .iter()
        .filter_map(|b| b.metadata.name.clone())
        .collect();
    let mut runs = databases::job_runs(MODULE.id, name, jobs, &owners);
    let stored = runs.iter().any(Run::stored);
    newest(&mut runs, 20);
    Backups {
        ready: store.as_ref().is_some_and(|s| s.in_use) && state == State::Ready,
        endpoints,
        store,
        schedules,
        runs,
        stored,
        recovery_window: None,
        archive_failure: None,
    }
}

/// How to connect, and the app user when the server names one.
fn connection(namespace: &str, name: &str, server: &MariaDb) -> (Connection, Option<AppUser>) {
    let spec = &server.spec;
    let replication = spec.replication.as_ref().and_then(|r| r.enabled) == Some(true);
    let service = if replication {
        format!("{name}-primary")
    } else {
        name.to_owned()
    };
    let username = filled(spec.username.as_ref());
    let database = filled(spec.database.as_ref());
    let password = (
        spec.password_secret_key_ref
            .as_ref()
            .and_then(|r| filled(r.name.as_ref())),
        spec.password_secret_key_ref
            .as_ref()
            .and_then(|r| filled(Some(&r.key)))
            .unwrap_or_else(|| "password".to_owned()),
    );
    let app = match (&username, &password.0) {
        (Some(user), Some(secret)) => Some(AppUser {
            username: user.clone(),
            database: database.clone(),
            secret: secret.clone(),
            password_key: password.1.clone(),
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
        secret: password
            .0
            .or_else(|| {
                spec.root_password_secret_key_ref
                    .as_ref()
                    .and_then(|r| filled(r.name.as_ref()))
            })
            .unwrap_or_else(|| format!("{name}-root")),
        username_key: None,
        password_key: password.1,
        options: None,
    };
    (connection, app)
}

/// One `MariaDB` as a database, with its `Backup`s and the newest twenty backup Jobs.
///
/// The objects are the cluster port's answers, which become typed here; the `MariaDB` also stays
/// as read for [`Database::object`], so an edit starts from every field the server has.
///
/// # Errors
///
/// When one of the objects does not read as its kind.
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    backups: &[DynamicObject],
    jobs: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let server: MariaDb = try_parsed(object)?;
    let name = object.metadata.name.clone().unwrap_or_default();
    // Only this server's own backups, so another server's unreadable one does not hide this one.
    let backups = backups
        .iter()
        .filter(|b| {
            b.data
                .pointer("/spec/mariaDbRef/name")
                .and_then(serde_json::Value::as_str)
                == Some(name.as_str())
        })
        .map(try_parsed)
        .collect::<Result<Vec<Backup>, _>>()?;
    let jobs = jobs
        .iter()
        .map(try_parsed)
        .collect::<Result<Vec<Job>, _>>()?;
    let spec = &server.spec;
    let status = server.status.as_ref();
    let members = spec.replicas.map_or(1, i64::from);
    let state = state(&server);
    let ready = if state == State::Ready { members } else { 0 };
    let condition = status
        .and_then(|s| s.conditions.as_ref())
        .and_then(|all| all.iter().find(|c| c.r#type == "Ready"));
    let image = filled(spec.image.as_ref());
    let (connection, app) = connection(namespace, &name, &server);
    Ok(Database {
        origin: zeabur_model::Origin::complete(
            "k8s.mariadb.com/v1alpha1",
            "MariaDB",
            Some(namespace),
            &name,
        ),
        engine: Engine::Mariadb,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", SERVERS.group, SERVERS.version),
        api_group: SERVERS.group.to_owned(),
        api_group_version: SERVERS.version.to_owned(),
        kind: SERVERS.kind.to_owned(),
        resource: SERVERS.resource.to_owned(),
        state,
        phase: condition.map(|c| c.reason.clone()),
        message: condition
            .filter(|c| c.status != MariaDbStatusConditionsStatus::True)
            .and_then(|c| filled(Some(&c.message))),
        members,
        ready,
        primary: filled(status.and_then(|s| s.current_primary.as_ref())),
        version: image
            .as_deref()
            .and_then(databases::tag)
            .map(str::to_owned)
            .or_else(|| filled(status.and_then(|s| s.default_version.as_ref()))),
        image,
        storage: spec
            .storage
            .as_ref()
            .and_then(|s| s.size.as_ref())
            .and_then(databases::quantity),
        storage_class: spec
            .storage
            .as_ref()
            .and_then(|s| filled(s.storage_class_name.as_ref())),
        claims: Vec::new(),
        resources: spec
            .resources
            .as_ref()
            .and_then(|r| serde_json::to_value(r).ok()),
        connection,
        app,
        backups: backups_of(namespace, &name, state, &backups, &jobs),
        created_at: server.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(object),
        unmanaged: false,
        unreadable: None,
        name,
    })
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
        super::database(namespace, object, backups, jobs).unwrap()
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
        assert_eq!((db.state, db.ready), (State::Ready, 1));
        assert_eq!(db.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.connection.host, "maria.shop.svc");
        assert_eq!(db.connection.secret, "maria-app");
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
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.phase.as_deref(), Some("Initializing"));
        assert_eq!(db.connection.host, "maria-primary.shop.svc");
        assert_eq!(db.app, None);
    }

    #[test]
    fn a_backup_that_does_not_match_its_definition_makes_the_server_not_readable() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"}, "spec": {}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"mariaDbRef": {"name": "maria"}}
        }));
        let error = super::database("shop", &server, &[backup], &[]).unwrap_err();
        assert_eq!(
            (error.kind.as_str(), error.name.as_str()),
            ("Backup", "nightly")
        );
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
        assert!(super::database("shop", &server, &[other], &[]).is_ok());
    }
}
