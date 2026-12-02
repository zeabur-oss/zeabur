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
//! [psmdb-cr]: https://docs.percona.com/percona-operator-for-mongodb/operator.html
//! [psmdb-expose]: https://docs.percona.com/percona-operator-for-mongodb/expose.html
//! [psmdb-users]: https://docs.percona.com/percona-operator-for-mongodb/users.html
//! [psmdb-backups]: https://docs.percona.com/percona-operator-for-mongodb/backups.html

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::PersistentVolumeClaimSpec;
use serde::Deserialize;
use serde_json::Value;
use zeabur_kube::DynamicObject;
use zeabur_model::{Field, ViewGap};

use crate::backups::{Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State, Store};
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled, filled_time};

/// The operator release the views follow, named in a gap.
const VERSION: &str = "Percona Operator for MongoDB v1.23.1";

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
        Some("initializing") | None => State::Progressing,
        Some(_) => State::Unknown,
    }
}

fn outcome(word: Option<&str>) -> Outcome {
    match word {
        Some("ready") => Outcome::Succeeded,
        Some("error" | "rejected") => Outcome::Failed,
        Some("waiting" | "requested" | "running") | None => Outcome::Running,
        Some(_) => Outcome::Unknown,
    }
}

/// `PerconaServerMongoDB` as the cluster serves it: each field Zeabur reads is a [`Field`], so one
/// of another shape than the CRD gives it is a gap, not an empty value.
#[derive(Default, Deserialize)]
#[serde(default)]
struct ClusterWire {
    spec: Option<SpecWire>,
    status: StatusWire,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SpecWire {
    image: Field<String>,
    replsets: Field<Vec<Replset>>,
    secrets: Field<Secrets>,
    backup: Field<BackupSpec>,
    users: Field<Vec<User>>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct StatusWire {
    state: Field<String>,
    message: Field<String>,
    mongo_version: Field<String>,
    observed_generation: Field<i64>,
    replsets: Field<BTreeMap<String, ReplsetStatus>>,
    conditions: Field<Vec<Condition>>,
}

/// What a `PerconaServerMongoDB` or one of its backups says that Zeabur could not read, by what
/// it would have decided.
#[derive(Default)]
struct Gaps {
    /// The replica sets and the cluster's state: without them the state is not known.
    state: Vec<ViewGap>,
    /// The replica sets, the users Secret and the users: without them there is no connection.
    connection: Vec<ViewGap>,
    /// Shown values: the image, the version, the message, the storage and the resources.
    shown: Vec<ViewGap>,
    /// The backup settings, the conditions and the backups: what backups can do is not known.
    backups: Vec<ViewGap>,
}

impl ClusterWire {
    /// The fields as read, each gap named in `gaps` by what needs the field.
    fn resolve(&self, gaps: &mut Gaps) -> ClusterView {
        let status = &self.status;
        let default = SpecWire::default();
        let spec = self.spec.as_ref().unwrap_or(&default);
        if self.spec.is_none() {
            for own in [
                &mut gaps.state,
                &mut gaps.connection,
                &mut gaps.shown,
                &mut gaps.backups,
            ] {
                own.push(ViewGap::unset("spec", VERSION));
            }
        }
        let mut replsets = Vec::new();
        let replsets_read = spec
            .replsets
            .get("spec.replsets", VERSION, &mut replsets)
            .cloned()
            .unwrap_or_default();
        for own in [&mut gaps.state, &mut gaps.connection, &mut gaps.shown] {
            own.extend(replsets.iter().cloned());
        }
        let mut own = Vec::new();
        let state = status.state.get("status.state", VERSION, &mut own);
        gaps.state.extend(own.iter().cloned());
        gaps.backups.extend(own);
        ClusterView {
            spec: ClusterSpec {
                image: spec
                    .image
                    .get("spec.image", VERSION, &mut gaps.shown)
                    .cloned(),
                replsets: replsets_read,
                secrets: spec
                    .secrets
                    .get("spec.secrets", VERSION, &mut gaps.connection)
                    .cloned()
                    .unwrap_or_default(),
                backup: spec
                    .backup
                    .get("spec.backup", VERSION, &mut gaps.backups)
                    .cloned()
                    .unwrap_or_default(),
                users: spec
                    .users
                    .get("spec.users", VERSION, &mut gaps.connection)
                    .cloned()
                    .unwrap_or_default(),
            },
            status: ClusterStatus {
                state: state.cloned(),
                message: status
                    .message
                    .get("status.message", VERSION, &mut gaps.shown)
                    .cloned(),
                mongo_version: status
                    .mongo_version
                    .get("status.mongoVersion", VERSION, &mut gaps.shown)
                    .cloned(),
                observed_generation: status
                    .observed_generation
                    .get("status.observedGeneration", VERSION, &mut gaps.backups)
                    .copied(),
                replsets: status
                    .replsets
                    .get("status.replsets", VERSION, &mut gaps.state)
                    .cloned()
                    .unwrap_or_default(),
                conditions: status
                    .conditions
                    .get("status.conditions", VERSION, &mut gaps.backups)
                    .cloned()
                    .unwrap_or_default(),
            },
        }
    }
}

/// What Zeabur concludes from a `PerconaServerMongoDB`, read from [`ClusterWire`] [psmdb-cr].
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct ClusterView {
    spec: ClusterSpec,
    status: ClusterStatus,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct ClusterSpec {
    image: Option<String>,
    replsets: Vec<Replset>,
    secrets: Secrets,
    backup: BackupSpec,
    users: Vec<User>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Replset {
    name: Option<String>,
    size: Option<i64>,
    volume_spec: Option<VolumeSpec>,
    resources: Option<Value>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct VolumeSpec {
    persistent_volume_claim: Option<PersistentVolumeClaimSpec>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Secrets {
    users: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct BackupSpec {
    enabled: bool,
    tasks: Vec<Task>,
    storages: BTreeMap<String, Storage>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Task {
    name: Option<String>,
    schedule: Option<String>,
    enabled: Option<bool>,
    storage_name: Option<String>,
    retention: Option<Retention>,
    keep: Option<i64>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Retention {
    count: Option<i64>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Storage {
    s3: S3,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct S3 {
    bucket: Option<String>,
    prefix: Option<String>,
    endpoint_url: Option<String>,
    credentials_secret: Option<String>,
    region: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct User {
    name: Option<String>,
    db: Option<String>,
    password_secret_ref: Option<PasswordRef>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct PasswordRef {
    name: Option<String>,
    key: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ClusterStatus {
    state: Option<String>,
    message: Option<String>,
    mongo_version: Option<String>,
    observed_generation: Option<i64>,
    replsets: BTreeMap<String, ReplsetStatus>,
    conditions: Vec<Condition>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct ReplsetStatus {
    ready: Option<i64>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Condition {
    #[serde(rename = "type")]
    type_: String,
    status: String,
}

/// The fields of a `PerconaServerMongoDBBackup` that Zeabur reads [psmdb-backups].
#[derive(Default, Deserialize)]
#[serde(default)]
struct BackupWire {
    spec: BackupObjectSpec,
    status: Field<BackupStatus>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BackupObjectSpec {
    cluster_name: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct BackupStatus {
    state: Option<String>,
    start: Option<String>,
    completed: Option<String>,
    error: Option<String>,
    destination: Option<String>,
}

fn s3_store(name: &str, storage: &Storage, enabled: bool, retention: Option<String>) -> Store {
    let s3 = &storage.s3;
    let destination = filled(s3.bucket.as_ref()).map(|bucket| {
        filled(s3.prefix.as_ref()).map_or_else(
            || format!("s3://{bucket}"),
            |prefix| format!("s3://{bucket}/{prefix}"),
        )
    });
    Store {
        name: name.to_owned(),
        destination,
        endpoint: filled(s3.endpoint_url.as_ref()),
        secret: filled(s3.credentials_secret.as_ref()),
        region: filled(s3.region.as_ref()),
        retention,
        in_use: enabled,
    }
}

/// `b` as a run of the cluster `name`, or `None` when it is not one; a gap in its status goes to
/// `gaps`.
fn run_of(b: &DynamicObject, name: &str, target: &Target, gaps: &mut Vec<ViewGap>) -> Option<Run> {
    let backup_name = b.metadata.name.as_deref().unwrap_or_default();
    // A backup that is not the shape of its kind has no readable `spec.clusterName`: it
    // cannot be tied to this cluster, so it is left out, and it blanks no database.
    let run = read::<BackupWire>(b, VERSION).ok()?;
    if run.spec.cluster_name.as_deref() != Some(name) {
        return None;
    }
    let mut own = Vec::new();
    let status = run
        .status
        .get("status", VERSION, &mut own)
        .cloned()
        .unwrap_or_default();
    let outcome = if own.is_empty() {
        outcome(status.state.as_deref())
    } else {
        Outcome::Unknown
    };
    gaps.extend(own.into_iter().map(|gap| gap.of(backup_name)));
    Some(Run {
        unreadable: None,
        name: b.metadata.name.clone().unwrap_or_default(),
        provider: MODULE.id.to_owned(),
        targets: vec![target.clone()],
        outcome,
        started_at: filled_time(status.start.as_ref())
            .or_else(|| b.metadata.creation_timestamp.as_ref().map(|t| t.0)),
        finished_at: filled_time(status.completed.as_ref()),
        message: filled(status.error.as_ref()),
        restore_from: (outcome == Outcome::Succeeded)
            .then(|| filled(status.destination.as_ref()))
            .flatten(),
        object: None,
    })
}

/// The cluster's backups: where they go, the scheduled tasks, and the newest twenty runs.
fn backups_of(
    namespace: &str,
    cluster: &DynamicObject,
    view: &ClusterView,
    name: &str,
    backups: &[DynamicObject],
    gaps: &mut Vec<ViewGap>,
) -> Backups {
    let backup = &view.spec.backup;
    let enabled = backup.enabled;
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
    };
    let mut schedules: Vec<Schedule> = backup
        .tasks
        .iter()
        .filter_map(|task| {
            let cron = task.schedule.as_ref()?;
            Some(Schedule {
                name: format!(
                    "{namespace}/{name}/{}",
                    task.name.as_deref().unwrap_or_default()
                ),
                provider: MODULE.id.to_owned(),
                cron: cron.clone(),
                paused: !enabled || task.enabled == Some(false),
                targets: vec![target.clone()],
                note: None,
                ..Schedule::default()
            })
        })
        .collect();
    schedules.sort_by(|a, b| a.name.cmp(&b.name));
    let store = backup
        .storages
        .get_key_value(STORAGE)
        .or_else(|| backup.storages.iter().next())
        .map(|(storage_name, storage)| {
            let retention = backup
                .tasks
                .iter()
                .find(|t| t.storage_name.as_ref() == Some(storage_name))
                .and_then(|t| t.retention.as_ref().and_then(|r| r.count).or(t.keep))
                .map(|count| count.to_string());
            s3_store(storage_name, storage, enabled, retention)
        });
    let mut runs: Vec<Run> = backups
        .iter()
        .filter_map(|b| run_of(b, name, &target, gaps))
        .collect();
    let stored = runs.iter().any(Run::stored);
    newest(&mut runs, 20);
    // The operator has seen this spec, restarted the members with the backup agents and given
    // them the storage: `PBMReady` is "PBMConfigurationIsUpToDate".
    let seen = cluster.metadata.generation.is_some()
        && view.status.observed_generation == cluster.metadata.generation;
    let pbm = view
        .status
        .conditions
        .iter()
        .any(|c| c.type_ == "PBMReady" && c.status == "True");
    let ready =
        gaps.is_empty() && enabled && seen && pbm && view.status.state.as_deref() == Some("ready");
    Backups {
        endpoints: backup
            .storages
            .values()
            .map(|s| filled(s.s3.endpoint_url.as_ref()))
            .collect(),
        store,
        schedules,
        runs,
        stored,
        ready,
        recovery_window: None,
        archive_failure: None,
        unread: unique(gaps),
    }
}

/// The first user of `spec.users`. Without `passwordSecretRef` the operator keeps its password in
/// `<cluster>-custom-user-secret` under the user's name, letters and digits only
/// (`pkg/controller/perconaservermongodb/custom_users.go`, `pkg/psmdb/secret/secret.go`, v1.23.1).
fn app_user(view: &ClusterView, name: &str) -> Option<AppUser> {
    let user = view.spec.users.first()?;
    let username = user.name.clone()?;
    let database = Some(user.db.clone().unwrap_or_else(|| "admin".to_owned()));
    let reference = user.password_secret_ref.as_ref();
    let secret = reference
        .and_then(|r| r.name.clone())
        .unwrap_or_else(|| format!("{name}-custom-user-secret"));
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
/// A field that does not read leaves out only what needs it: without the replica sets or
/// `status.state` the state is unknown, without them or the Secrets there is no connection,
/// without the backup settings what backups can do is not known. `Database::unread` and
/// `Backups::unread` say which field.
///
/// # Errors
///
/// When the cluster is not a map of `spec` and `status`. A backup that is not the shape of its kind
/// is left out.
pub fn database(
    namespace: &str,
    cluster: &DynamicObject,
    backups: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let name = cluster.metadata.name.clone().unwrap_or_default();
    let wire: ClusterWire = read(cluster, VERSION)?;
    let mut gaps = Gaps::default();
    let view = wire.resolve(&mut gaps);
    let replset = view.spec.replsets.first();
    let rs = replset
        .and_then(|r| r.name.clone())
        .unwrap_or_else(|| "rs0".to_owned());
    let members = replset.and_then(|r| r.size).unwrap_or(3);
    let ready = view
        .status
        .replsets
        .get(&rs)
        .and_then(|r| r.ready)
        .unwrap_or(0);
    let word = filled(view.status.state.as_ref());
    let image = filled(view.spec.image.as_ref());
    let version = filled(view.status.mongo_version.as_ref())
        .or_else(|| image.as_deref().and_then(databases::tag).map(str::to_owned));
    let secret = filled(view.spec.secrets.users.as_ref())
        .unwrap_or_else(|| OPERATOR_USERS_SECRET.to_owned());
    let claim = replset
        .and_then(|r| r.volume_spec.as_ref())
        .and_then(|v| v.persistent_volume_claim.as_ref());
    let backups = backups_of(namespace, cluster, &view, &name, backups, &mut gaps.backups);
    let connected = gaps.connection.is_empty();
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
        state: if gaps.state.is_empty() {
            state(word.as_deref(), members, ready)
        } else {
            State::Unknown
        },
        phase: word,
        message: filled(view.status.message.as_ref()),
        members,
        ready,
        primary: None,
        version,
        image,
        storage: claim
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .map(|q| q.0.clone()),
        storage_class: claim.and_then(|c| c.storage_class_name.clone()),
        claims: Vec::new(),
        resources: replset.and_then(|r| r.resources.clone()),
        connection: if connected {
            Connection {
                host: format!("{name}-{rs}.{namespace}.svc"),
                port: 27017,
                database: Some("admin".to_owned()),
                username: None,
                secret,
                username_key: Some("MONGODB_DATABASE_ADMIN_USER".to_owned()),
                password_key: "MONGODB_DATABASE_ADMIN_PASSWORD".to_owned(),
                options: Some(format!("replicaSet={rs}")),
            }
        } else {
            Connection {
                host: String::new(),
                port: 0,
                database: None,
                username: None,
                secret: String::new(),
                username_key: None,
                password_key: String::new(),
                options: None,
            }
        },
        app: app_user(&view, &name).filter(|_| connected),
        backups,
        created_at: cluster.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(cluster),
        pods: Vec::new(),
        restored: databases::restored(cluster),
        unmanaged: false,
        unread: unique(&[gaps.state, gaps.shown, gaps.connection].concat()),
        unreadable: None,
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn database(namespace: &str, cluster: &DynamicObject, backups: &[DynamicObject]) -> Database {
        super::database(namespace, cluster, backups).unwrap()
    }

    #[test]
    fn no_state_yet_is_starting_and_an_unknown_word_is_unknown() {
        assert_eq!(state(None, 3, 0), State::Progressing);
        assert_eq!(state(Some("aNewState"), 3, 0), State::Unknown);
        assert_eq!(outcome(None), Outcome::Running);
        assert_eq!(outcome(Some("aNewState")), Outcome::Unknown);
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
                    "enabled": true,
                    "storages": {"backups": {"type": "s3", "s3": {
                        "bucket": "b", "prefix": "shop", "endpointUrl": "http://s3:8333",
                        "credentialsSecret": "mongo-backups-s3"}}},
                    "tasks": [{"name": "daily", "enabled": true, "schedule": "0 3 * * *",
                               "storageName": "backups",
                               "retention": {"type": "count", "count": 7, "deleteFromStorage": true}}]
                }
            },
            "status": {"state": "ready", "mongoVersion": "8.0.32-14", "observedGeneration": 2,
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
            "spec": {"image": "x:1", "replsets": [{"name": "rs0", "size": 3}],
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
            "spec": {"image": "x:1", "replsets": [{"name": "rs0", "size": 3}],
                     "backup": {"enabled": false, "tasks": [{"name": "d", "schedule": "0 3 * * *"}]}},
            "status": {"state": "initializing"}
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
                    "spec": {"replsets": [{"name": "rs0", "size": 1}], "users": users}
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
            "passwordSecretRef": {"name": "shop-login", "key": "pw"}}]))
        .unwrap();
        assert_eq!(
            (own.secret.as_str(), own.password_key.as_str()),
            ("shop-login", "pw")
        );
    }

    #[test]
    fn a_field_of_another_shape_still_lists_the_cluster_and_leaves_out_what_needs_it() {
        let broken = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"image": "percona/percona-server-mongodb:8.0.32-14", "replsets": "rs0"},
            "status": {"state": "ready"}
        }));
        let db = database("shop", &broken, &[]);
        assert_eq!(db.name, "mongo");
        assert_eq!(db.unreadable, None);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.connection.host, "");
        assert_eq!(db.app, None);
        assert_eq!(db.version.as_deref(), Some("8.0.32-14"));
        assert_eq!(db.unread.len(), 1);
        assert_eq!(db.unread[0].path, "spec.replsets");
        assert_eq!(db.unread[0].version, "Percona Operator for MongoDB v1.23.1");
    }

    #[test]
    fn a_backup_field_of_another_shape_leaves_out_only_the_backups() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"replsets": [{"name": "rs0", "size": 1}]},
            "status": {"state": "ready", "replsets": {"rs0": {"ready": 1}}}
        }));
        let backup = |cluster: &str| {
            object(serde_json::json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBBackup",
                "metadata": {"name": "now-1", "namespace": "shop"},
                "spec": {"clusterName": cluster}, "status": "failed"
            }))
        };
        let db = database("shop", &cluster, &[backup("mongo")]);
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.unread, Vec::<ViewGap>::new());
        assert_eq!(db.backups.runs.len(), 1);
        assert!(!db.backups.ready);
        assert_eq!(db.backups.unread.len(), 1);
        assert_eq!(db.backups.unread[0].object.as_deref(), Some("now-1"));
        assert_eq!(db.backups.runs[0].outcome, Outcome::Unknown);
        assert_eq!(
            database("shop", &cluster, &[backup("other")])
                .backups
                .unread,
            Vec::<ViewGap>::new()
        );
    }

    #[test]
    fn a_cluster_without_a_spec_is_unknown_not_empty() {
        let mut cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "status": {"state": "ready"}
        }));
        for spec in [None, Some(Value::Null)] {
            if let Some(spec) = spec {
                cluster.data["spec"] = spec;
            }
            let db = database("shop", &cluster, &[]);
            assert_eq!(db.state, State::Unknown);
            assert_eq!(db.connection.host, "");
            assert_eq!(db.unread, [ViewGap::unset("spec", VERSION)]);
            assert_eq!(db.backups.unread, [ViewGap::unset("spec", VERSION)]);
            assert!(!db.backups.ready);
        }
    }

    #[test]
    fn a_backup_that_is_not_the_shape_of_its_kind_does_not_blank_the_cluster() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"replsets": [{"name": "rs0", "size": 1}]},
            "status": {"state": "ready", "replsets": {"rs0": {"ready": 1}}}
        }));
        let broken = |name: &str, spec: Value| {
            object(serde_json::json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBBackup",
                "metadata": {"name": name, "namespace": "shop"}, "spec": spec
            }))
        };
        let db = database(
            "shop",
            &cluster,
            &[
                broken("nobody", Value::Null),
                broken("theirs", serde_json::json!({"clusterName": 3})),
                broken("text", serde_json::json!("mongo")),
            ],
        );
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.unreadable, None);
        assert_eq!(db.unread, Vec::<ViewGap>::new());
        assert_eq!(db.backups.runs.len(), 0);
    }

    #[test]
    fn a_newer_operator_with_extra_fields_and_a_new_state_still_reads() {
        let cluster = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "spec": {"image": "x:1", "futureSpec": {"a": 1},
                     "replsets": [{"name": "rs0", "size": 1, "futureReplset": true}]},
            "status": {"state": "hibernating", "futureStatus": 1}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBBackup",
            "metadata": {"name": "now-1", "namespace": "shop"},
            "spec": {"clusterName": "mongo", "futureSpec": 1},
            "status": {"state": "archiving", "futureStatus": 1}
        }));
        let db = database("shop", &cluster, &[backup]);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.backups.runs[0].outcome, Outcome::Unknown);
    }
}
