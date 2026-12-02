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
//! [mdb-api]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/docs/api_reference.md
//! [mdb-backup]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/docs/logical_backup.md
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

mod view;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::DynamicObject;
use zeabur_model::ViewGap;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};

use self::view::{Backup, S3, Server, StatusCondition};
use crate::backups::{Run, Schedule, Target, TargetKind, newest};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State, Store};
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled};

/// The mariadb-operator release the views follow, named in a gap.
const VERSION: &str = "mariadb-operator 26.10.2";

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

/// What a `MariaDB` or a `Backup` says that Zeabur could not read, by what it would have decided.
#[derive(Default)]
struct Gaps {
    /// `spec.suspend`, `spec.replicas` and the conditions: without them the state is not known.
    state: Vec<ViewGap>,
    /// The Service, the port and the user: without them there is no connection to give.
    connection: Vec<ViewGap>,
    /// Shown values: the image, the storage, the resources and the primary.
    shown: Vec<ViewGap>,
    /// The `Backup` objects: without them what backups can do is not known.
    backups: Vec<ViewGap>,
}

/// What Zeabur concludes from a `MariaDB`, each field read or named as a gap.
struct Facts {
    suspend: bool,
    replicas: Option<i64>,
    replication: bool,
    image: Option<String>,
    port: Option<i64>,
    database: Option<String>,
    username: Option<String>,
    password_secret: Option<String>,
    password_key: Option<String>,
    root_secret: Option<String>,
    storage: Option<String>,
    storage_class: Option<String>,
    resources: Option<serde_json::Value>,
    conditions: Vec<StatusCondition>,
    current_primary: Option<String>,
    default_version: Option<String>,
}

fn facts(view: &Server, gaps: &mut Gaps) -> Facts {
    let default = view::ServerSpec::default();
    let spec = view.spec.as_ref().unwrap_or(&default);
    if view.spec.is_none() {
        for own in [&mut gaps.state, &mut gaps.connection, &mut gaps.shown] {
            own.push(ViewGap::unset("spec", VERSION));
        }
    }
    let password = spec.password_secret_key_ref.get(
        "spec.passwordSecretKeyRef",
        VERSION,
        &mut gaps.connection,
    );
    let storage = spec.storage.get("spec.storage", VERSION, &mut gaps.shown);
    let status = view.status.as_ref();
    Facts {
        suspend: spec.suspend.get("spec.suspend", VERSION, &mut gaps.state) == Some(&true),
        replicas: spec
            .replicas
            .get("spec.replicas", VERSION, &mut gaps.state)
            .copied(),
        replication: spec
            .replication
            .get("spec.replication", VERSION, &mut gaps.connection)
            .and_then(|r| r.enabled)
            == Some(true),
        image: spec
            .image
            .get("spec.image", VERSION, &mut gaps.shown)
            .and_then(|i| filled(Some(i))),
        port: spec
            .port
            .get("spec.port", VERSION, &mut gaps.connection)
            .copied(),
        database: spec
            .database
            .get("spec.database", VERSION, &mut gaps.connection)
            .and_then(|d| filled(Some(d))),
        username: spec
            .username
            .get("spec.username", VERSION, &mut gaps.connection)
            .and_then(|u| filled(Some(u))),
        password_secret: password.and_then(|r| filled(r.name.as_ref())),
        password_key: password.and_then(|r| filled(r.key.as_ref())),
        root_secret: spec
            .root_password_secret_key_ref
            .get(
                "spec.rootPasswordSecretKeyRef",
                VERSION,
                &mut gaps.connection,
            )
            .and_then(|r| filled(r.name.as_ref())),
        storage: storage
            .and_then(|s| s.size.as_ref())
            .and_then(databases::quantity),
        storage_class: storage.and_then(|s| filled(s.storage_class_name.as_ref())),
        resources: spec.resources.clone(),
        conditions: status
            .and_then(|s| {
                s.conditions
                    .get("status.conditions", VERSION, &mut gaps.state)
            })
            .cloned()
            .unwrap_or_default(),
        current_primary: status
            .and_then(|s| {
                s.current_primary
                    .get("status.currentPrimary", VERSION, &mut gaps.shown)
            })
            .and_then(|p| filled(Some(p))),
        default_version: status
            .and_then(|s| {
                s.default_version
                    .get("status.defaultVersion", VERSION, &mut gaps.shown)
            })
            .and_then(|v| filled(Some(v))),
    }
}

/// The state of a `MariaDB`: paused while `spec.suspend` holds, else by the kstatus generic rule
/// over its conditions [kstatus-generic].
fn state(meta: &ObjectMeta, facts: &Facts) -> State {
    if facts.suspend {
        return State::Paused;
    }
    let status = GenericStatus {
        observed_generation: None,
        conditions: facts
            .conditions
            .iter()
            .map(|c| Condition {
                type_: c.r#type.clone().unwrap_or_default(),
                status: c.status.clone().unwrap_or_default(),
                reason: c.reason.clone(),
                message: c.message.clone(),
            })
            .collect(),
    };
    let readiness = readiness::generic(meta, &status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => State::Ready,
        Status::Current if status.conditions.is_empty() => State::Progressing,
        Status::Current => State::Unknown,
    }
}

/// A `Backup`, read.
struct BackupRead {
    name: String,
    max_retention: Option<String>,
    schedule: Option<(Option<String>, bool)>,
    s3: Option<S3>,
    /// The fields that do not read, of this `Backup`.
    gaps: Vec<ViewGap>,
}

fn read_backup(object: &DynamicObject) -> Result<BackupRead, NotReadable> {
    let view: Backup = read(object, VERSION)?;
    let mut gaps = Vec::new();
    let name = object.metadata.name.clone().unwrap_or_default();
    let schedule = view.spec.schedule.get("spec.schedule", VERSION, &mut gaps);
    let max_retention = view
        .spec
        .max_retention
        .get("spec.maxRetention", VERSION, &mut gaps)
        .and_then(|r| filled(Some(r)));
    let s3 = view
        .spec
        .storage
        .get("spec.storage", VERSION, &mut gaps)
        .and_then(|s| s.s3.as_ref())
        .cloned();
    Ok(BackupRead {
        schedule: schedule.map(|s| (s.cron.clone(), s.suspend == Some(true))),
        max_retention,
        s3,
        gaps: gaps.into_iter().map(|gap| gap.of(&name)).collect(),
        name,
    })
}

fn backups_of(
    namespace: &str,
    name: &str,
    state: State,
    backups: &[BackupRead],
    jobs: &[Job],
    unread: Vec<ViewGap>,
) -> Backups {
    let mine: Vec<&BackupRead> = backups.iter().collect();
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
    };
    let mut schedules: Vec<Schedule> = mine
        .iter()
        .filter_map(|b| {
            let (cron, suspended) = b.schedule.as_ref()?;
            Some(Schedule {
                name: format!("{namespace}/{}", b.name),
                provider: MODULE.id.to_owned(),
                cron: filled(cron.as_ref())?,
                paused: *suspended,
                targets: vec![target.clone()],
                note: None,
                ..Schedule::default()
            })
        })
        .collect();
    schedules.sort_by(|a, b| a.name.cmp(&b.name));
    let store_of = |b: &BackupRead, s3: &S3| Store {
        name: b.name.clone(),
        destination: filled(s3.bucket.as_ref()).map(|bucket| {
            filled(s3.prefix.as_ref()).map_or_else(
                || format!("s3://{bucket}"),
                |prefix| format!("s3://{bucket}/{prefix}"),
            )
        }),
        endpoint: filled(s3.endpoint.as_ref()).map(|host| {
            let tls = s3.tls.as_ref().and_then(|t| t.enabled) == Some(true);
            format!("{}://{host}", if tls { "https" } else { "http" })
        }),
        secret: s3
            .secret_access_key_secret_key_ref
            .as_ref()
            .and_then(|r| filled(r.name.as_ref())),
        region: filled(s3.region.as_ref()),
        retention: b.max_retention.clone(),
        in_use: !b.schedule.as_ref().is_some_and(|(_, suspended)| *suspended),
    };
    let with_s3: Vec<(&BackupRead, &S3)> = mine
        .iter()
        .filter_map(|b| Some((*b, b.s3.as_ref()?)))
        .collect();
    let store = mine
        .iter()
        .find(|b| b.schedule.is_some())
        .or_else(|| mine.first())
        .and_then(|b| Some(store_of(b, b.s3.as_ref()?)));
    let endpoints = with_s3
        .iter()
        .map(|(b, s3)| store_of(b, s3).endpoint)
        .collect();
    let owners: Vec<String> = mine.iter().map(|b| b.name.clone()).collect();
    let mut runs = databases::job_runs(MODULE.id, name, jobs, &owners);
    let stored = runs.iter().any(Run::stored);
    newest(&mut runs, 20);
    Backups {
        ready: unread.is_empty()
            && store.as_ref().is_some_and(|s| s.in_use)
            && state == State::Ready,
        endpoints,
        store,
        schedules,
        runs,
        stored,
        recovery_window: None,
        archive_failure: None,
        unread,
    }
}

/// How to connect, and the app user when the server names one.
fn connection(namespace: &str, name: &str, facts: &Facts) -> (Connection, Option<AppUser>) {
    let service = if facts.replication {
        format!("{name}-primary")
    } else {
        name.to_owned()
    };
    let password = (
        facts.password_secret.clone(),
        facts
            .password_key
            .clone()
            .unwrap_or_else(|| "password".to_owned()),
    );
    let app = match (&facts.username, &password.0) {
        (Some(user), Some(secret)) => Some(AppUser {
            username: user.clone(),
            database: facts.database.clone(),
            secret: secret.clone(),
            password_key: password.1.clone(),
        }),
        _ => None,
    };
    let connection = Connection {
        host: format!("{service}.{namespace}.svc"),
        port: facts
            .port
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(3306),
        database: facts.database.clone(),
        username: facts.username.clone(),
        secret: password
            .0
            .or_else(|| facts.root_secret.clone())
            .unwrap_or_else(|| format!("{name}-root")),
        username_key: None,
        password_key: password.1,
        options: None,
    };
    (connection, app)
}

/// One `MariaDB` as a database, with its `Backup`s and the newest twenty backup Jobs.
///
/// The objects are the cluster port's answers, which are read through views of the fields
/// Zeabur uses; the `MariaDB` also stays as read for [`Database::object`], so an edit starts
/// from every field the server has.
///
/// A field that does not read leaves out only what needs it: without `spec.suspend`,
/// `spec.replicas` or the conditions the state is unknown, without the user or the port there is no
/// connection, without a `Backup`'s fields what backups can do is not known. `Database::unread` and
/// `Backups::unread` say which field.
///
/// # Errors
///
/// When one of the objects is not the shape of its kind at all.
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    backups: &[DynamicObject],
    jobs: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let view: Server = read(object, VERSION)?;
    let mut gaps = Gaps::default();
    let facts = facts(&view, &mut gaps);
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
        .map(read_backup)
        .collect::<Result<Vec<_>, _>>()?;
    let jobs = jobs
        .iter()
        .map(crate::try_parsed)
        .collect::<Result<Vec<Job>, _>>()?;
    gaps.backups
        .extend(backups.iter().flat_map(|b| b.gaps.iter().cloned()));
    let members = facts.replicas.unwrap_or(1);
    let state = if gaps.state.is_empty() {
        state(&object.metadata, &facts)
    } else {
        State::Unknown
    };
    let ready = if state == State::Ready { members } else { 0 };
    let condition = facts
        .conditions
        .iter()
        .find(|c| c.r#type.as_deref() == Some("Ready"));
    let (connection, app) = if gaps.connection.is_empty() {
        connection(namespace, &name, &facts)
    } else {
        let blank = Connection {
            host: String::new(),
            port: 0,
            database: None,
            username: None,
            secret: String::new(),
            username_key: None,
            password_key: String::new(),
            options: None,
        };
        (blank, None)
    };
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
        phase: condition.and_then(|c| c.reason.clone()),
        message: condition
            .filter(|c| c.status.as_deref() != Some("True"))
            .and_then(|c| filled(c.message.as_ref())),
        members,
        ready,
        primary: facts.current_primary.clone(),
        version: facts
            .image
            .as_deref()
            .and_then(databases::tag)
            .map(str::to_owned)
            .or_else(|| facts.default_version.clone()),
        image: facts.image.clone(),
        storage: facts.storage.clone(),
        storage_class: facts.storage_class.clone(),
        claims: Vec::new(),
        resources: facts.resources.clone(),
        connection,
        app,
        backups: backups_of(
            namespace,
            &name,
            state,
            &backups,
            &jobs,
            unique(&gaps.backups),
        ),
        created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(object),
        unmanaged: false,
        unread: unique(&[gaps.state, gaps.shown, gaps.connection].concat()),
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
    fn a_backup_field_of_another_shape_still_lists_the_server_and_leaves_out_its_backups() {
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
        let db = database("shop", &server, &[backup], &[]);
        assert_eq!(db.unreadable, None);
        assert_eq!(db.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.unread, Vec::<ViewGap>::new());
        assert!(!db.backups.ready);
        assert_eq!(db.backups.unread.len(), 1);
        let gap = &db.backups.unread[0];
        assert_eq!(gap.object.as_deref(), Some("nightly"));
        assert_eq!(gap.path, "spec.schedule");
        assert_eq!(gap.version, "mariadb-operator 26.10.2");
    }

    #[test]
    fn a_server_field_of_another_shape_leaves_out_only_what_needs_it() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"image": "mariadb:11.8.3", "port": "3306", "replicas": 1},
            "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "Ready", "message": ""}]}
        }));
        let db = database("shop", &server, &[], &[]);
        assert_eq!(db.unreadable, None);
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.connection.port, 0);
        assert_eq!(db.connection.host, "");
        assert_eq!(db.app, None);
        assert_eq!(db.unread.len(), 1);
        assert_eq!(db.unread[0].path, "spec.port");
    }

    #[test]
    fn a_server_the_operator_has_not_reported_on_is_starting() {
        let fresh = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"storage": {"size": "5Gi"}}
        }));
        assert_eq!(database("shop", &fresh, &[], &[]).state, State::Progressing);
    }

    #[test]
    fn a_server_without_a_spec_is_unknown_not_empty() {
        let mut server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "Ready", "message": ""}]}
        }));
        server.data["spec"] = Value::Null;
        let db = database("shop", &server, &[], &[]);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.connection.host, "");
        assert_eq!(db.unread, [ViewGap::unset("spec", VERSION)]);
    }

    #[test]
    fn a_newer_operator_with_extra_fields_and_a_new_condition_status_still_reads() {
        let server = object(serde_json::json!({
            "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
            "metadata": {"name": "maria", "namespace": "shop"},
            "spec": {"image": "mariadb:11.8.3", "futureSpec": {"a": 1},
                     "storage": {"size": "5Gi", "futureStorage": true}},
            "status": {"conditions": [{"type": "Ready", "status": "Maybe", "reason": "R",
                                       "message": "", "futureField": 1}],
                       "futureStatus": 1}
        }));
        let db = database("shop", &server, &[], &[]);
        assert_eq!(db.version.as_deref(), Some("11.8.3"));
        assert_eq!(db.storage.as_deref(), Some("5Gi"));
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
