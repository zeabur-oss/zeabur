//! Percona Operator for MongoDB: MongoDB replica sets from `PerconaServerMongoDB` objects, and
//! their Percona Backup for MongoDB (PBM) backups [psmdb-cr].
//!
//! # As a database
//!
//! A `PerconaServerMongoDB` runs one StatefulSet per replica set, `<cluster>-<replset>`, behind
//! the Service of the same name on port 27017 [psmdb-expose]. Zeabur shows the first replica set
//! (its forms make one, `rs0`, without sharding). `status.state` is the operator's word for the
//! cluster (`initializing`, `ready`, `error`, `stopping`, `paused`), and
//! `status.replsets.<name>.ready` counts the members ready [psmdb-cr]. Each member's data is in the
//! claim `mongod-data-<cluster>-<replset>-<n>`, from the StatefulSet's claim template. The
//! operator's system users and their passwords are in the Secret `spec.secrets.users`, which
//! the operator defaults to `percona-server-mongodb-users`, one name for every cluster of a
//! namespace (`psmdb_defaults.go`, v1.23.1); Zeabur's form names `<cluster>-secrets`. Applications
//! connect as the database admin (`MONGODB_DATABASE_ADMIN_USER`, `…_PASSWORD`) [psmdb-users].
//!
//! # Backups
//!
//! The backup agent runs next to each member once `spec.backup.enabled` is true. Where backups go
//! is a storage of `spec.backup.storages`; scheduled backups are `spec.backup.tasks`, each with a
//! five-field cron schedule and a retention count; an on-demand backup is a
//! `PerconaServerMongoDBBackup` naming the cluster and the storage, whose `status.state` is
//! `waiting`, `requested`, `running`, `ready`, `error` or `rejected` [psmdb-backups].
//!
//!
//! After generating, `BTreeMap<String, IntOrString>` is replaced with `BTreeMap<String, Quantity>`
//! (and `pub use crate::Quantity;` added to the generated `prelude`), because the integer of
//! `IntOrString` is 32 bits and a quantity is not.
//!
//! [psmdb-cr]: https://docs.percona.com/percona-operator-for-mongodb/operator.html
//! [psmdb-expose]: https://docs.percona.com/percona-operator-for-mongodb/expose.html
//! [psmdb-users]: https://docs.percona.com/percona-operator-for-mongodb/users.html
//! [psmdb-backups]: https://docs.percona.com/percona-operator-for-mongodb/backups.html

pub mod crd;

use std::collections::BTreeMap;

use zeabur_kube::DynamicObject;

use self::crd::perconaservermongodbbackups::PerconaServerMongoDbBackup;
use self::crd::perconaservermongodbs::{PerconaServerMongoDb, PerconaServerMongoDbBackupStorages};
use crate::backups::{Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State, Store};
use crate::{Module, NotReadable, Read, filled, filled_time, try_parsed};

/// The module.
pub static MODULE: Module = Module {
    id: "percona-server-mongodb",
    component: Some("percona-mongodb"),
    capability: "mongodb",
    reads: &[CLUSTERS, BACKUPS],
    http: &[],
};

/// `psmdb.percona.com/v1` `PerconaServerMongoDB`, in the project's namespace.
pub const CLUSTERS: Read = Read {
    group: "psmdb.percona.com",
    version: "v1",
    resource: "perconaservermongodbs",
    kind: "PerconaServerMongoDB",
};

/// `psmdb.percona.com/v1` `PerconaServerMongoDBBackup`, in the project's namespace.
pub const BACKUPS: Read = Read {
    group: "psmdb.percona.com",
    version: "v1",
    resource: "perconaservermongodbbackups",
    kind: "PerconaServerMongoDBBackup",
};

/// `psmdb.percona.com/v1` `PerconaServerMongoDBRestore`, in the project's namespace.
pub const RESTORES: Read = Read {
    group: "psmdb.percona.com",
    version: "v1",
    resource: "perconaservermongodbrestores",
    kind: "PerconaServerMongoDBRestore",
};

/// The storage name Zeabur gives a database's backup target.
pub const STORAGE: &str = "backups";

fn state(word: Option<&str>, members: i64, ready: i64) -> State {
    match word {
        Some("ready") => databases::by_members(members, ready),
        Some("error") => State::Failed,
        Some("paused" | "stopping") => State::Paused,
        Some("initializing") => State::Progressing,
        Some(_) | None => State::Unknown,
    }
}

fn outcome(word: Option<&str>) -> Outcome {
    match word {
        Some("ready") => Outcome::Succeeded,
        Some("error" | "rejected") => Outcome::Failed,
        Some("waiting" | "requested" | "running") => Outcome::Running,
        Some(_) | None => Outcome::Unknown,
    }
}

fn s3_store(
    name: &str,
    storage: &PerconaServerMongoDbBackupStorages,
    enabled: bool,
    retention: Option<String>,
) -> Store {
    let s3 = storage.s3.as_ref();
    let destination = s3
        .and_then(|s3| filled(Some(&s3.bucket)).map(|bucket| (bucket, s3)))
        .map(|(bucket, s3)| {
            filled(s3.prefix.as_ref()).map_or_else(
                || format!("s3://{bucket}"),
                |prefix| format!("s3://{bucket}/{prefix}"),
            )
        });
    Store {
        name: name.to_owned(),
        destination,
        endpoint: s3.and_then(|s| filled(s.endpoint_url.as_ref())),
        secret: s3.and_then(|s| filled(s.credentials_secret.as_ref())),
        region: s3.and_then(|s| filled(s.region.as_ref())),
        retention,
        in_use: enabled,
    }
}

/// The cluster's backups: where they go, the scheduled tasks, and the newest twenty runs.
fn backups_of(
    namespace: &str,
    cluster: &PerconaServerMongoDb,
    name: &str,
    backups: &[PerconaServerMongoDbBackup],
) -> Backups {
    let spec = cluster.spec.backup.as_ref();
    let enabled = spec.is_some_and(|b| b.enabled);
    let tasks = spec.and_then(|b| b.tasks.as_deref()).unwrap_or_default();
    let storages = spec.and_then(|b| b.storages.as_ref());
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
    };
    let mut schedules: Vec<Schedule> = tasks
        .iter()
        .filter_map(|task| {
            let cron = task.schedule.as_ref()?;
            Some(Schedule {
                name: format!("{namespace}/{name}/{}", task.name),
                provider: MODULE.id.to_owned(),
                cron: cron.clone(),
                paused: !enabled || !task.enabled,
                targets: vec![target.clone()],
                note: None,
                ..Schedule::default()
            })
        })
        .collect();
    schedules.sort_by(|a, b| a.name.cmp(&b.name));
    let store = storages
        .and_then(|all| all.get_key_value(STORAGE).or_else(|| all.iter().next()))
        .map(|(storage_name, storage)| {
            let retention = tasks
                .iter()
                .find(|t| t.storage_name.as_ref() == Some(storage_name))
                .and_then(|t| t.retention.as_ref().and_then(|r| r.count).or(t.keep))
                .map(|count| count.to_string());
            s3_store(storage_name, storage, enabled, retention)
        });
    let mut runs: Vec<Run> = backups
        .iter()
        .filter(|b| b.spec.cluster_name.as_deref() == Some(name))
        .map(|b| {
            let status = b.status.as_ref();
            let outcome = outcome(status.and_then(|s| s.state.as_deref()));
            Run {
                unreadable: None,
                name: b.metadata.name.clone().unwrap_or_default(),
                provider: MODULE.id.to_owned(),
                targets: vec![target.clone()],
                outcome,
                started_at: filled_time(status.and_then(|s| s.start.as_ref()))
                    .or_else(|| b.metadata.creation_timestamp.as_ref().map(|t| t.0)),
                finished_at: filled_time(status.and_then(|s| s.completed.as_ref())),
                message: filled(status.and_then(|s| s.error.as_ref())),
                restore_from: (outcome == Outcome::Succeeded)
                    .then(|| filled(status.and_then(|s| s.destination.as_ref())))
                    .flatten(),
                object: None,
            }
        })
        .collect();
    let stored = runs.iter().any(Run::stored);
    newest(&mut runs, 20);
    // The operator has seen this spec, restarted the members with the backup agents and given
    // them the storage: `PBMReady` is "PBMConfigurationIsUpToDate".
    let status = cluster.status.as_ref();
    let seen = cluster.metadata.generation.is_some()
        && status.and_then(|s| s.observed_generation) == cluster.metadata.generation;
    let pbm = status
        .and_then(|s| s.conditions.as_ref())
        .is_some_and(|all| {
            all.iter()
                .any(|c| c.r#type == "PBMReady" && c.status == "True")
        });
    let ready = enabled && seen && pbm && status.and_then(|s| s.state.as_deref()) == Some("ready");
    Backups {
        endpoints: storages
            .into_iter()
            .flat_map(BTreeMap::values)
            .map(|s| {
                s.s3.as_ref()
                    .and_then(|s3| filled(s3.endpoint_url.as_ref()))
            })
            .collect(),
        store,
        schedules,
        runs,
        stored,
        ready,
        recovery_window: None,
        archive_failure: None,
    }
}

/// The first user of `spec.users`. Without `passwordSecretRef` the operator keeps its password in
/// `<cluster>-custom-user-secret` under the user's name, letters and digits only
/// (`pkg/controller/perconaservermongodb/custom_users.go`, `pkg/psmdb/secret/secret.go`, v1.23.1).
fn app_user(cluster: &PerconaServerMongoDb, name: &str) -> Option<AppUser> {
    let user = cluster.spec.users.as_ref()?.first()?;
    let username = user.name.clone();
    let database = Some(user.db.clone().unwrap_or_else(|| "admin".to_owned()));
    let reference = user.password_secret_ref.as_ref();
    let secret = reference.map_or_else(|| format!("{name}-custom-user-secret"), |r| r.name.clone());
    let password_key = reference.map_or_else(
        || username.clone(),
        |r| r.key.clone().unwrap_or_else(|| "password".to_owned()),
    );
    Some(AppUser {
        username,
        database,
        secret,
        password_key,
    })
}

/// The users Secret of a cluster that does not set `spec.secrets.users`.
const OPERATOR_USERS_SECRET: &str = "percona-server-mongodb-users";

/// One `PerconaServerMongoDB` as a database, with its backups. Runs are the newest twenty.
///
/// The objects are the cluster port's answers, which become typed here; the cluster also stays as
/// read for [`Database::object`], so an edit starts from every field the cluster has.
///
/// # Errors
///
/// When one of the objects does not read as its kind.
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    backups: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let cluster: PerconaServerMongoDb = try_parsed(object)?;
    let own = object.metadata.name.as_deref();
    // Only this cluster's own backups, so another cluster's unreadable one does not hide this one.
    let backups = backups
        .iter()
        .filter(|b| {
            b.data
                .pointer("/spec/clusterName")
                .and_then(serde_json::Value::as_str)
                == own
        })
        .map(try_parsed)
        .collect::<Result<Vec<PerconaServerMongoDbBackup>, _>>()?;
    let name = cluster.metadata.name.clone().unwrap_or_default();
    let spec = &cluster.spec;
    let status = cluster.status.as_ref();
    let replset = spec.replsets.iter().flatten().next();
    let rs = replset
        .and_then(|r| r.name.clone())
        .unwrap_or_else(|| "rs0".to_owned());
    let members = replset.map_or(3, |r| i64::from(r.size));
    let ready = status
        .and_then(|s| s.replsets.as_ref())
        .and_then(|all| all.get(&rs))
        .and_then(|r| r.ready)
        .map_or(0, i64::from);
    let word = filled(status.and_then(|s| s.state.as_ref()));
    let image = filled(Some(&spec.image));
    let version = filled(status.and_then(|s| s.mongo_version.as_ref()))
        .or_else(|| image.as_deref().and_then(databases::tag).map(str::to_owned));
    let secret = filled(spec.secrets.as_ref().and_then(|s| s.users.as_ref()))
        .unwrap_or_else(|| OPERATOR_USERS_SECRET.to_owned());
    let claim = replset.and_then(|r| r.volume_spec.persistent_volume_claim.as_ref());
    Ok(Database {
        origin: zeabur_model::Origin::complete(
            "psmdb.percona.com/v1",
            "PerconaServerMongoDB",
            Some(namespace),
            &name,
        ),
        engine: Engine::Mongodb,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", CLUSTERS.group, CLUSTERS.version),
        api_group: CLUSTERS.group.to_owned(),
        api_group_version: CLUSTERS.version.to_owned(),
        kind: CLUSTERS.kind.to_owned(),
        resource: CLUSTERS.resource.to_owned(),
        state: state(word.as_deref(), members, ready),
        phase: word,
        message: filled(status.and_then(|s| s.message.as_ref())),
        members,
        ready,
        primary: None,
        version,
        image,
        storage: claim
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .and_then(databases::quantity),
        storage_class: claim.and_then(|c| c.storage_class_name.clone()),
        claims: Vec::new(),
        resources: replset
            .and_then(|r| r.resources.as_ref())
            .and_then(|r| serde_json::to_value(r).ok()),
        connection: Connection {
            host: format!("{name}-{rs}.{namespace}.svc"),
            port: 27017,
            database: Some("admin".to_owned()),
            username: None,
            secret,
            username_key: Some("MONGODB_DATABASE_ADMIN_USER".to_owned()),
            password_key: "MONGODB_DATABASE_ADMIN_PASSWORD".to_owned(),
            options: Some(format!("replicaSet={rs}")),
        },
        app: app_user(&cluster, &name),
        backups: backups_of(namespace, &cluster, &name, &backups),
        created_at: cluster.metadata.creation_timestamp.as_ref().map(|t| t.0),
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

    fn database(namespace: &str, object: &DynamicObject, backups: &[DynamicObject]) -> Database {
        super::database(namespace, object, backups).unwrap()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_single_member_replica_set_with_backups_to_s3() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop", "generation": 2},
            "spec": {
                "image": "percona/percona-server-mongodb:8.0.32-14",
                "unsafeFlags": {"replsetSize": true},
                "replsets": [{"name": "rs0", "size": 1, "volumeSpec": {"persistentVolumeClaim": {
                    "storageClassName": "local-path",
                    "resources": {"requests": {"storage": "2Gi"}}}}}],
                "backup": {
                    "enabled": true, "image": "b:1",
                    "storages": {"backups": {"type": "s3", "s3": {
                        "bucket": "b", "prefix": "shop", "endpointUrl": "http://s3:8333",
                        "credentialsSecret": "mongo-backups-s3"}}},
                    "tasks": [{"name": "daily", "enabled": true, "schedule": "0 3 * * *",
                               "storageName": "backups",
                               "retention": {"type": "count", "count": 7, "deleteFromStorage": true}}]
                }
            },
            "status": {"state": "ready", "ready": 1, "size": 1, "mongoVersion": "8.0.32-14", "observedGeneration": 2,
                       "conditions": [{"type": "PBMReady", "status": "True"}],
                       "replsets": {"rs0": {"ready": 1, "size": 1, "status": "ready"}}}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBBackup",
            "metadata": {"name": "now-1", "namespace": "shop"},
            "spec": {"clusterName": "mongo", "storageName": "backups"},
            "status": {"state": "error", "error": "access denied", "start": "2026-10-20T00:00:00Z"}
        }));
        let db = database("shop", &cluster, &[backup]);
        assert_eq!(db.state, State::Ready);
        assert_eq!((db.members, db.ready), (1, 1));
        assert_eq!(db.storage_class.as_deref(), Some("local-path"));
        assert_eq!(db.connection.host, "mongo-rs0.shop.svc");
        assert_eq!(db.connection.secret, "percona-server-mongodb-users");
        let store = db.backups.store.unwrap();
        assert_eq!(store.destination.as_deref(), Some("s3://b/shop"));
        assert_eq!(store.retention.as_deref(), Some("7"));
        assert!(store.in_use);
        assert!(db.backups.ready);
        assert_eq!(db.backups.schedules[0].cron, "0 3 * * *");
        assert!(!db.backups.schedules[0].paused);
        assert_eq!(db.backups.runs[0].outcome, Outcome::Failed);
        assert_eq!(db.backups.runs[0].message.as_deref(), Some("access denied"));

        assert_eq!(db.backups.endpoints, [Some("http://s3:8333".to_owned())]);

        // Every storage is a place its backups may be, AWS S3's without an endpoint.
        let mut two = cluster.clone();
        two.data["spec"]["backup"]["storages"]["aws"] =
            serde_json::json!({"type": "s3", "s3": {"bucket": "a"}});
        assert_eq!(
            database("shop", &two, &[]).backups.endpoints,
            [None, Some("http://s3:8333".to_owned())]
        );

        // Backups just set up: the operator has not seen the spec yet.
        let mut changed = cluster;
        changed.metadata.generation = Some(3);
        assert!(!database("shop", &changed, &[]).backups.ready);
    }

    #[test]
    fn the_connection_reads_the_users_secret_the_cluster_names() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"image": "x:1", "replsets": [{"name": "rs0", "size": 3, "volumeSpec": {"emptyDir": {}}}],
                     "secrets": {"users": "mongo-secrets"}},
        }));
        assert_eq!(
            database("shop", &cluster, &[]).connection.secret,
            "mongo-secrets"
        );
    }

    #[test]
    fn schedules_pause_while_backups_are_off() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"image": "x:1", "replsets": [{"name": "rs0", "size": 3, "volumeSpec": {"emptyDir": {}}}],
                     "backup": {"enabled": false, "image": "b:1", "tasks": [{"name": "d", "enabled": true, "schedule": "0 3 * * *"}]}},
            "status": {"state": "initializing", "ready": 0, "size": 3}
        }));
        let db = database("shop", &cluster, &[]);
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.app, None);
        assert!(db.backups.schedules[0].paused);
        assert!(db.backups.store.is_none());
        assert!(!db.backups.ready);
    }

    #[test]
    fn the_app_user_reads_its_password_from_the_custom_user_secret() {
        let with = |users: Value| {
            database(
                "shop",
                &object(serde_json::json!({
                    "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                    "metadata": {"name": "mongo", "namespace": "shop"},
                    "spec": {"image": "x:1", "replsets": [{"name": "rs0", "size": 1, "volumeSpec": {"emptyDir": {}}}], "users": users}
                })),
                &[],
            )
            .app
        };
        let app = with(serde_json::json!([{"name": "app", "db": "app",
            "roles": [{"name": "readWrite", "db": "app"}]}]))
        .unwrap();
        assert_eq!(
            (app.username.as_str(), app.database.as_deref()),
            ("app", Some("app"))
        );
        assert_eq!(
            (app.secret.as_str(), app.password_key.as_str()),
            ("mongo-custom-user-secret", "app")
        );
        let own = with(serde_json::json!([{"name": "shop", "db": "shop",
            "passwordSecretRef": {"name": "shop-login", "key": "pw"},
            "roles": [{"name": "readWrite", "db": "shop"}]}]))
        .unwrap();
        assert_eq!(
            (own.secret.as_str(), own.password_key.as_str()),
            ("shop-login", "pw")
        );
    }

    #[test]
    fn a_cluster_that_does_not_match_its_definition_is_not_readable() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"replsets": [{"name": "rs0", "size": 3}]}
        }));
        let error = super::database("shop", &cluster, &[]).unwrap_err();
        assert_eq!(
            (error.kind.as_str(), error.name.as_str()),
            ("PerconaServerMongoDB", "mongo")
        );
    }
}
