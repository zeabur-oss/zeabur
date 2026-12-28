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
//! `waiting`, `requested`, `running`, `ready`, `error` or `rejected` [psmdb-backups]. As a backup
//! starts, the operator copies its storage into `status.s3` [psmdb-backup-start], which stays when
//! the cluster's storage changes.
//!
//! [psmdb-cr]: https://docs.percona.com/percona-operator-for-mongodb/operator.html
//! [psmdb-expose]: https://docs.percona.com/percona-operator-for-mongodb/expose.html
//! [psmdb-users]: https://docs.percona.com/percona-operator-for-mongodb/users.html
//! [psmdb-backups]: https://docs.percona.com/percona-operator-for-mongodb/backups.html
//! [psmdb-backup-start]: https://github.com/percona/percona-server-mongodb-operator/blob/v1.23.1/pkg/controller/perconaservermongodbbackup/backup.go

pub mod crd;
pub mod writes;

use std::collections::BTreeMap;

use zeabur_kube::{DynamicObject, Listed};
use zeabur_model::kernel::names::LABEL_DATABASE;

use self::crd::{
    BackupSettings, BackupState, ClusterSpec, ClusterState, ConditionStatus, ConditionType, EnvVar,
    PerconaServerMongoDB, PerconaServerMongoDBBackup, PerconaServerMongoDBRestore, S3, Storage,
    User,
};
use crate::backups::{
    Location, Outcome, Recorded, Run, Schedule, Target, TargetKind, stored_and_newest,
};
use crate::database_standing::Standing;
use crate::databases::{
    self, AppUser, Backups, Connection, Database, Engine, PerThreadCaches, RestoreFailure,
    RestoreStage, State, Store,
};
use crate::merge_patch::Json;
use crate::{Module, NotReadable, Read, filled, try_parsed, wire_name};

/// The module.
pub static MODULE: Module = Module {
    id: "percona-server-mongodb",
    component: Some("percona-mongodb"),
    capability: "mongodb",
    reads: &[CLUSTERS, BACKUPS, RESTORES],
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

/// A cluster with no status yet has not been seen by the operator: it is starting.
fn state(cluster: &PerconaServerMongoDB, members: i64, ready: i64) -> State {
    let status = cluster.status.as_ref();
    // Until the operator sees this spec, "ready" can refer to pods without backup agents.
    if cluster.metadata.generation.is_some()
        && status.and_then(|s| s.observed_generation) != cluster.metadata.generation
    {
        return State::Progressing;
    }
    match status.and_then(|s| s.state.as_ref()) {
        None | Some(ClusterState::Initializing) => State::Progressing,
        Some(ClusterState::Ready) => databases::by_members(members, ready),
        Some(ClusterState::Error) => State::Failed,
        Some(ClusterState::Paused | ClusterState::Stopping) => State::Paused,
        Some(ClusterState::Other(_)) => State::Unknown,
    }
}

/// A backup with no status yet is waiting to run.
const fn outcome(word: Option<BackupState>) -> Outcome {
    match word {
        Some(BackupState::Ready) => Outcome::Succeeded,
        Some(BackupState::Error | BackupState::Rejected) => Outcome::Failed,
        None | Some(BackupState::Waiting | BackupState::Requested | BackupState::Running) => {
            Outcome::Running
        }
        Some(BackupState::Unknown) => Outcome::Unknown,
    }
}

/// The bucket and the folder in it.
fn destination(s3: &S3) -> Option<String> {
    let bucket = filled(s3.bucket.as_ref())?;
    Some(filled(s3.prefix.as_ref()).map_or_else(
        || format!("s3://{bucket}"),
        |prefix| format!("s3://{bucket}/{prefix}"),
    ))
}

fn s3_store(name: &str, storage: &Storage, enabled: bool, retention: Option<String>) -> Store {
    let s3 = storage.s3.clone().unwrap_or_default();
    Store {
        name: name.to_owned(),
        destination: destination(&s3),
        endpoint: filled(s3.endpoint_url.as_ref()),
        secret_name: filled(s3.credentials_secret.as_ref()),
        region: filled(s3.region.as_ref()),
        retention,
        in_use: enabled,
    }
}

/// One `PerconaServerMongoDBBackup` as a run of the cluster `name`; none when it is another
/// cluster's.
///
/// An object that does not read can still say whose it is, and stays as a row that does not read.
/// One that does not say belongs to no cluster.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named. One that does not read can still say whose it is.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
fn run(object: &DynamicObject, name: &str, target: &Target) -> Option<Run> {
    // Read first, so that another cluster's backup is not parsed.
    let cluster = object
        .data
        .pointer("/spec/clusterName")
        .and_then(serde_json::Value::as_str);
    if cluster != Some(name) {
        return None;
    }
    let mut run = Run {
        error: None,
        name: object.metadata.name.clone().unwrap_or_default(),
        provider: MODULE.id.to_owned(),
        targets: vec![target.clone()],
        outcome: Outcome::Unknown,
        started_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
        finished_at: None,
        message: None,
        restore_from: None,
        location: None,
        location_unknown: false,
        recorded: None,
        object: None,
    };
    match try_parsed::<PerconaServerMongoDBBackup>(object) {
        Err(error) => run.error = Some(error.status()),
        Ok(backup) => {
            let status = backup.status.unwrap_or_default();
            run.outcome = outcome(status.state);
            run.started_at =
                crate::backups::started_at(status.start.map(|t| t.0), &object.metadata);
            run.finished_at = status.completed.map(|t| t.0);
            run.message = filled(status.error.as_ref());
            run.location = status.s3.as_ref().and_then(|s3| {
                Some(Location {
                    destination: destination(s3)?,
                    endpoint: filled(s3.endpoint_url.as_ref()),
                })
            });
            // As written, so a restore has every setting of the storage.
            run.recorded = object
                .data
                .pointer("/status/s3")
                .cloned()
                .map(Recorded::Storage);
            run.restore_from = (run.outcome == Outcome::Succeeded)
                .then(|| filled(status.destination.as_ref()))
                .flatten();
        }
    }
    Some(run)
}

/// The cluster's backups: where they go, the scheduled tasks, and the runs.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
fn backups_of(
    namespace: &str,
    state: State,
    parsed: &PerconaServerMongoDB,
    name: &str,
    backups: &[DynamicObject],
) -> Backups {
    let backup = parsed.spec.backup.clone().unwrap_or_default();
    let BackupSettings {
        enabled,
        tasks,
        storages,
    } = &backup;
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
        engine: Some(Engine::Mongodb),
    };
    let mut schedules: Vec<Schedule> = tasks
        .iter()
        .filter_map(|task| {
            let cron = task.schedule.as_ref()?;
            Some(Schedule {
                name: format!("{namespace}/{name}/{}", task.name),
                provider: MODULE.id.to_owned(),
                cron: cron.clone(),
                created_at: parsed.metadata.creation_timestamp.as_ref().map(|t| t.0),
                paused: !enabled || !task.enabled,
                targets: vec![target.clone()],
                note: None,
                ..Schedule::default()
            })
        })
        .collect();
    schedules.sort_by(|a, b| a.name.cmp(&b.name));
    let store = storages
        .get_key_value(STORAGE)
        .or_else(|| storages.iter().next())
        .map(|(storage_name, storage)| {
            let retention = tasks
                .iter()
                .find(|t| t.storage_name.as_ref() == Some(storage_name))
                .and_then(|t| t.retention.as_ref().and_then(|r| r.count).or(t.keep))
                .map(|count| count.to_string());
            s3_store(storage_name, storage, *enabled, retention)
        });
    let mut runs: Vec<Run> = backups
        .iter()
        .filter_map(|b| {
            let run = run(b, name, &target)?;
            let task = b.metadata.labels.as_ref().and_then(|l| {
                l.get("percona.com/backup-ancestor")
                    .or_else(|| l.get("ancestor"))
            });
            databases::record_run(&mut schedules, task.map(String::as_str), &run);
            Some(run)
        })
        .collect();
    for run in &mut runs {
        run.check_place();
    }
    let stored = runs.iter().any(Run::stored);
    let unreadable = runs.iter().any(|r| r.error.is_some());
    stored_and_newest(&mut runs, 20);
    let status = parsed.status.as_ref();
    // `PBMReady` means "PBMConfigurationIsUpToDate".
    let pbm = status.is_some_and(|s| {
        s.conditions
            .iter()
            .any(|c| c.kind == ConditionType::PbmReady && c.status == ConditionStatus::True)
    });
    let ready = *enabled
        && state == State::Ready
        && parsed.metadata.generation.is_some()
        && pbm
        && !unreadable;
    Backups {
        endpoints: storages
            .values()
            .map(|s| {
                s.s3.as_ref()
                    .and_then(|s3| filled(s3.endpoint_url.as_ref()))
            })
            .collect(),
        mariadb: BTreeMap::new(),
        store,
        schedules,
        runs,
        stored,
        ready,
        current: None,
        standing: Standing::default(),
        recovery_window: None,
        archive_failure: None,
        errors: Vec::new(),
    }
}

/// The first user of `spec.users`. Without `passwordSecretRef` the operator keeps its password in
/// `<cluster>-custom-user-secret` under the user's name, letters and digits only
/// (`pkg/controller/perconaservermongodb/custom_users.go`, `pkg/psmdb/secret/secret.go`, v1.23.1).
fn app_user(users: &[User], name: &str) -> Option<AppUser> {
    let user = users.first()?;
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
        secret_name: secret,
        password_key,
    })
}

/// The backup `cluster` was made from. The operator makes the cluster empty and ready first, then
/// its `PerconaServerMongoDBRestore` fills it, so the restores say how far it is: filled once one
/// succeeded, failed when all did. Without one, the apply stopped before it, it was deleted, or
/// the person may not read it: a cluster that is ready may be empty. One that does not read may
/// be a try of any cluster that still runs, so it is the same as none.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
fn restored(
    cluster: &DynamicObject,
    state: State,
    backups: &[DynamicObject],
    restores: &[DynamicObject],
) -> Option<databases::Restored> {
    let mut found = databases::restored(&cluster.metadata, state, Outcome::Unknown)?;
    let (read, unread) = restores
        .iter()
        .map(|r| try_parsed::<PerconaServerMongoDBRestore>(r).map(|parsed| (r, parsed)))
        .collect::<Listed<_, _>>()
        .partial();
    let tries: Vec<_> = read
        .into_iter()
        .filter(|(_, r)| r.spec.cluster_name == cluster.metadata.name)
        .map(|(object, r)| (object, r.spec, r.status.unwrap_or_default()))
        .collect();
    if tries
        .iter()
        .any(|(_, _, status)| status.state == Some(BackupState::Ready))
    {
        return databases::restored(&cluster.metadata, state, Outcome::Succeeded);
    }
    let newest = tries
        .iter()
        .max_by_key(|(object, ..)| object.metadata.creation_timestamp.as_ref().map(|t| t.0))
        .filter(|_| unread.is_empty());
    let Some((_, spec, status)) = newest else {
        return Some(found);
    };
    let all_failed = tries
        .iter()
        .all(|(_, _, status)| outcome(status.state) == Outcome::Failed);
    if all_failed {
        found.stage = RestoreStage::Failed;
        found.failure = Some(RestoreFailure {
            message: filled(status.error.as_ref()),
            again: if tries.iter().all(|(_, other, _)| other == spec) {
                again(&found, spec, backups, restores)
            } else {
                None
            },
        });
    } else if tries
        .iter()
        .any(|(_, _, s)| outcome(s.state) == Outcome::Running)
    {
        return databases::restored(&cluster.metadata, state, Outcome::Running);
    }
    Some(found)
}

/// Retry only the backup named on the copy, in the same bucket and at the same address.
#[expect(clippy::disallowed_types, reason = "reads the operator's objects")]
fn again(
    copy: &databases::Restored,
    spec: &crd::RestoreSpec,
    backups: &[DynamicObject],
    restores: &[DynamicObject],
) -> Option<Json> {
    let name = copy.backup.as_ref()?;
    let object = backups
        .iter()
        .find(|b| b.metadata.name.as_ref() == Some(name))?;
    let backup = try_parsed::<PerconaServerMongoDBBackup>(object).ok()?;
    let status = backup.status?;
    let start = crate::backups::started_at(status.start.map(|t| t.0), &object.metadata);
    let source = spec.backup_source.as_ref()?;
    let from: S3 = serde_json::from_value(source.s3.clone()?).ok()?;
    let store = status.s3?;
    if backup.spec.cluster_name != copy.from
        || status.state != Some(BackupState::Ready)
        || copy.taken_at.is_some_and(|time| Some(time) != start)
        || source.destination.as_deref()? != filled(status.destination.as_ref())?
        || from.bucket? != store.bucket?
        || filled(from.endpoint_url.as_ref()) != filled(store.endpoint_url.as_ref())
    {
        return None;
    }
    let cluster = spec.cluster_name.as_deref()?;
    let first = writes::restore_name(cluster);
    let mut name = first.clone();
    let mut number = 1_u32;
    while restores
        .iter()
        .any(|r| r.metadata.name.as_ref() == Some(&name))
    {
        number += 1;
        name = format!("{first}-{number}");
    }
    let mut retry = PerconaServerMongoDBRestore::new(&name, spec.clone());
    retry.metadata.labels = Some(BTreeMap::from([(
        LABEL_DATABASE.to_owned(),
        cluster.to_owned(),
    )]));
    serde_json::to_value(retry).ok()
}

/// Whether each replica set has the per-thread caches a MongoDB 8 needs; none for an earlier one.
fn per_thread_caches(spec: &ClusterSpec, version: Option<&str>) -> Option<PerThreadCaches> {
    version.filter(|v| writes::mongo_8_or_later(v))?;
    let set = |env: &EnvVar| {
        writes::sets_per_thread_caches(&env.name, env.value.as_deref().unwrap_or_default())
    };
    Some(if spec.replsets.iter().all(|r| r.env.iter().any(set)) {
        PerThreadCaches::Set
    } else {
        PerThreadCaches::Missing
    })
}

/// The users Secret of a cluster that does not set `spec.secrets.users`.
const OPERATOR_USERS_SECRET: &str = "percona-server-mongodb-users";

/// One `PerconaServerMongoDB` as a database, with its backups. Runs are every stored backup and the
/// newest twenty others.
///
/// A cluster with no status yet is starting. A backup that does not read is a run that says so.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
///
/// # Errors
///
/// When the cluster does not read as its kind: a missing `spec`, a replica set without `size`, a
/// status that is not the shape the CRD gives.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn database(
    namespace: &str,
    cluster: &DynamicObject,
    backups: &[DynamicObject],
    restores: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let parsed = try_parsed::<PerconaServerMongoDB>(cluster)?;
    let name = cluster.metadata.name.clone().unwrap_or_default();
    let spec = &parsed.spec;
    let status = parsed.status.as_ref();
    let replset = spec.replsets.first();
    let rs = replset
        .and_then(|r| r.name.clone())
        .unwrap_or_else(|| "rs0".to_owned());
    let members = replset.map_or(3, |r| r.size);
    let ready = status
        .and_then(|s| s.replsets.get(&rs))
        .map_or(0, |r| r.ready);
    let word = status.and_then(|s| s.state.as_ref());
    let image = filled(spec.image.as_ref());
    let version = status
        .and_then(|s| filled(s.mongo_version.as_ref()))
        .or_else(|| image.as_deref().and_then(databases::tag).map(str::to_owned));
    let secret = spec
        .secrets
        .as_ref()
        .and_then(|s| filled(s.users.as_ref()))
        .unwrap_or_else(|| OPERATOR_USERS_SECRET.to_owned());
    let claim = replset
        .and_then(|r| r.volume_spec.as_ref())
        .and_then(|v| v.persistent_volume_claim.as_ref());
    let state = state(&parsed, members, ready);
    let source = restored(cluster, state, backups, restores);
    let backups = backups_of(namespace, state, &parsed, &name, backups);
    let caches = per_thread_caches(spec, version.as_deref().or(image.as_deref()));
    Ok(Database {
        display_name: databases::display_name(&cluster.metadata),
        provenance: zeabur_graph::provenance(&cluster.metadata),
        group: None,
        origin: zeabur_model::ObjectReference::complete(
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
        state,
        readiness: None,
        conditions: crate::conditions(cluster)?,
        phase: word.and_then(wire_name),
        message: status.and_then(|s| filled(s.message.as_ref())),
        members,
        ready,
        primary: None,
        version,
        patch_version: None,
        automatic_updates: Some(
            spec.upgrade_options
                .as_ref()
                .is_some_and(crd::UpgradeOptions::updates),
        ),
        image,
        storage: claim
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .map(|q| q.0.clone()),
        storage_class: claim.and_then(|c| c.storage_class_name.clone()),
        claims: Vec::new(),
        resources: replset.and_then(|r| r.resources.clone()),
        connection: Connection {
            host: format!("{name}-{rs}.{namespace}.svc"),
            port: 27017,
            database: Some("admin".to_owned()),
            username: None,
            secret_name: secret,
            username_key: Some("MONGODB_DATABASE_ADMIN_USER".to_owned()),
            password_key: "MONGODB_DATABASE_ADMIN_PASSWORD".to_owned(),
            options: Some(format!("replicaSet={rs}")),
        },
        app: app_user(&spec.users, &name),
        backups,
        backup_abilities: None,
        shell: None,
        created_at: cluster.metadata.creation_timestamp.as_ref().map(|t| t.0),
        per_thread_caches: caches,
        object: databases::written(cluster),
        pods: Vec::new(),
        restored: source,
        unmanaged: false,
        errors: Vec::new(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn database(namespace: &str, cluster: &DynamicObject, backups: &[DynamicObject]) -> Database {
        super::database(namespace, cluster, backups, &[]).unwrap()
    }

    fn cluster(spec: Value, status: Option<Value>) -> DynamicObject {
        let mut cluster = json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop", "generation": 2},
        });
        cluster["spec"] = spec;
        if let Some(status) = status {
            cluster["status"] = status;
        }
        object(cluster)
    }

    fn backup(name: &str, spec: Value, status: Option<Value>) -> DynamicObject {
        let mut backup = json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBBackup",
            "metadata": {"name": name, "namespace": "shop"},
        });
        backup["spec"] = spec;
        if let Some(status) = status {
            backup["status"] = status;
        }
        object(backup)
    }

    #[test]
    fn per_thread_caches_are_set_or_missing_from_mongodb_8() {
        let caches = |image: &str, env: Value| {
            let spec =
                json!({"image": image, "replsets": [{"name": "rs0", "size": 1, "env": env}]});
            database("shop", &cluster(spec, None), &[]).per_thread_caches
        };
        let tunables = |value: &str| json!([{"name": "GLIBC_TUNABLES", "value": value}]);
        let (seven, eight) = ("mongo:7.0.12", "mongo:8.0.4");
        assert_eq!(caches(seven, json!([])), None);
        assert_eq!(caches(eight, json!([])), Some(PerThreadCaches::Missing));
        assert_eq!(
            caches(eight, tunables("glibc.pthread.rseq=0")),
            Some(PerThreadCaches::Missing)
        );
        assert_eq!(
            caches(eight, tunables("a=b:glibc.pthread.rseq=1")),
            Some(PerThreadCaches::Set)
        );
    }

    #[test]
    fn a_ready_copy_is_restored_once_its_restore_is_done() {
        let mut copy = cluster(
            json!({"replsets": [{"name": "rs0", "size": 1}]}),
            Some(
                json!({"state": "ready", "observedGeneration": 2, "replsets": {"rs0": {"ready": 1, "size": 1}}}),
            ),
        );
        copy.metadata.annotations = Some(BTreeMap::from([(
            "zeabur.com/restored-from".to_owned(),
            "shop".to_owned(),
        )]));
        let restore = |cluster: &str, state: &str| {
            object(json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBRestore",
                "metadata": {"name": "r", "namespace": "shop"},
                "spec": {"clusterName": cluster}, "status": {"state": state}
            }))
        };
        let stage = |restores: &[DynamicObject]| {
            super::database("shop", &copy, &[], restores)
                .unwrap()
                .restored
                .unwrap()
                .stage
        };
        assert_eq!(
            stage(&[restore("mongo", "running")]),
            RestoreStage::Restoring
        );
        assert_eq!(stage(&[restore("mongo", "error")]), RestoreStage::Failed);
        assert_eq!(stage(&[restore("mongo", "ready")]), RestoreStage::Restored);
        assert_eq!(
            stage(&[restore("mongo", "running"), restore("mongo", "error")]),
            RestoreStage::Restoring
        );
        // The apply stopped before the restore, or the person may not read the restores.
        assert_eq!(stage(&[]), RestoreStage::Unknown);
        assert_eq!(stage(&[restore("other", "ready")]), RestoreStage::Unknown);
        let tried = |hour: u8, state: &str| {
            let mut tried = restore("mongo", state);
            tried.metadata.creation_timestamp = Some(
                serde_json::from_value(json!(format!("2026-10-01T{hour:02}:00:00Z"))).unwrap(),
            );
            tried
        };
        assert_eq!(
            stage(&[tried(1, "error"), tried(2, "running")]),
            RestoreStage::Restoring
        );
        assert_eq!(
            stage(&[tried(1, "error"), tried(2, "ready"), tried(3, "error")]),
            RestoreStage::Restored
        );
        // One that does not read may be a newer try.
        let mut odd = tried(2, "running");
        odd.data["spec"] = json!("mongo");
        assert_eq!(
            stage(&[tried(1, "error"), odd.clone()]),
            RestoreStage::Unknown
        );
        assert_eq!(stage(&[tried(1, "ready"), odd]), RestoreStage::Restored);
    }

    #[test]
    fn a_failed_restore_says_why_and_can_be_made_again_under_a_free_name() {
        let mut copy = cluster(
            json!({"replsets": [{"name": "rs0", "size": 1}]}),
            Some(
                json!({"state": "ready", "observedGeneration": 2, "replsets": {"rs0": {"ready": 1, "size": 1}}}),
            ),
        );
        copy.metadata.annotations = Some(BTreeMap::from([
            ("zeabur.com/restored-from".to_owned(), "shop".to_owned()),
            ("zeabur.com/restored-backup".to_owned(), "daily".to_owned()),
        ]));
        let daily = backup(
            "daily",
            json!({"clusterName":"shop"}),
            Some(json!({
                "state":"ready", "destination":"s3://b/mongo-restore", "s3":{"bucket":"b"}
            })),
        );
        let restore = |name: &str, hour: u8, state: &str, error: &str| {
            object(json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBRestore",
                "metadata": {"name": name, "namespace": "shop", "uid": name,
                             "creationTimestamp": format!("2026-10-01T{hour:02}:00:00Z")},
                "spec": {"clusterName": "mongo", "backupSource": {
                    "type": "logical", "destination": format!("s3://b/{name}"),
                    "s3": {"bucket": "b", "credentialsSecret": "keys"}}},
                "status": {"state": state, "error": error}
            }))
        };
        let failure = |restores: &[DynamicObject]| {
            super::database("shop", &copy, std::slice::from_ref(&daily), restores)
                .unwrap()
                .restored
                .unwrap()
                .failure
        };
        let first = restore("mongo-restore", 1, "error", "no agent");
        let failed = failure(std::slice::from_ref(&first)).unwrap();
        assert_eq!(failed.message.as_deref(), Some("no agent"));
        assert_eq!(
            failed.again.unwrap(),
            json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBRestore",
                "metadata": {"name": "mongo-restore-2", "labels": {"zeabur.com/database": "mongo"}},
                "spec": {"clusterName": "mongo", "backupSource": {
                    "type": "logical", "destination": "s3://b/mongo-restore",
                    "s3": {"bucket": "b", "credentialsSecret": "keys"}}}
            })
        );

        let second = restore("mongo-restore-2", 2, "rejected", "no bucket");
        let failed = failure(&[second.clone(), first.clone()]).unwrap();
        assert_eq!(failed.message.as_deref(), Some("no bucket"));
        assert!(failed.again.is_none());
        assert!(
            failure(std::slice::from_ref(&second))
                .unwrap()
                .again
                .is_none()
        );

        for other in ["running", "waiting", "ready"] {
            for hour in [0, 3] {
                let other = restore("other", hour, other, "");
                assert_eq!(failure(&[first.clone(), other, second.clone()]), None);
            }
        }
        assert_eq!(failure(&[]), None);
    }

    #[test]
    fn a_single_member_replica_set_with_backups_to_s3() {
        let cluster = object(json!({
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
        let failed = backup(
            "now-1",
            json!({"clusterName": "mongo", "storageName": "backups"}),
            Some(
                json!({"state": "error", "error": "access denied", "start": "2026-10-20T00:00:00Z"}),
            ),
        );
        let db = database("shop", &cluster, &[failed]);
        assert_eq!(db.state, State::Ready);
        assert_eq!((db.members, db.ready), (1, 1));
        assert_eq!(db.storage_class.as_deref(), Some("local-path"));
        assert_eq!(db.connection.host, "mongo-rs0.shop.svc");
        assert_eq!(db.connection.secret_name, "percona-server-mongodb-users");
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
            json!({"type": "s3", "s3": {"bucket": "a"}});
        assert_eq!(
            database("shop", &two, &[]).backups.endpoints,
            [None, Some("http://s3:8333".to_owned())]
        );

        // Backups just set up: the operator has not seen the spec yet.
        let mut changed = cluster;
        changed.metadata.generation = Some(3);
        let db = database("shop", &changed, &[]);
        assert!(!db.backups.ready);
        assert_eq!(db.state, State::Progressing);
        changed.data["status"]["observedGeneration"] = Value::Null;
        assert_eq!(database("shop", &changed, &[]).state, State::Progressing);
    }

    #[test]
    fn the_connection_reads_the_users_secret_the_cluster_names() {
        let cluster = cluster(
            json!({"image": "x:1", "replsets": [{"name": "rs0", "size": 3}],
                   "secrets": {"users": "mongo-secrets"}}),
            None,
        );
        assert_eq!(
            database("shop", &cluster, &[]).connection.secret_name,
            "mongo-secrets"
        );
    }

    #[test]
    fn schedules_pause_while_backups_are_off() {
        let cluster = cluster(
            json!({"image": "x:1", "replsets": [{"name": "rs0", "size": 3}],
                   "backup": {"enabled": false, "tasks": [
                       {"name": "d", "enabled": true, "schedule": "0 3 * * *"}]}}),
            Some(json!({"state": "initializing"})),
        );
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
                &cluster(
                    json!({"replsets": [{"name": "rs0", "size": 1}], "users": users}),
                    None,
                ),
                &[],
            )
            .app
        };
        let app = with(json!([{"name": "app", "db": "app",
            "roles": [{"name": "readWrite", "db": "app"}]}]))
        .unwrap();
        assert_eq!(
            (app.username.as_str(), app.database.as_deref()),
            ("app", Some("app"))
        );
        assert_eq!(
            (app.secret_name.as_str(), app.password_key.as_str()),
            ("mongo-custom-user-secret", "app")
        );
        let own = with(json!([{"name": "shop", "db": "shop", "roles": [],
            "passwordSecretRef": {"name": "shop-login", "key": "pw"}}]))
        .unwrap();
        assert_eq!(
            (own.secret_name.as_str(), own.password_key.as_str()),
            ("shop-login", "pw")
        );
    }

    #[test]
    fn a_cluster_without_status_is_progressing_and_a_status_that_does_not_read_is_a_gap() {
        let spec = json!({"replsets": [{"name": "rs0", "size": 1}]});
        let db = database("shop", &cluster(spec.clone(), None), &[]);
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.phase, None);
        for status in [
            json!("ready"),
            json!({"state": 3}),
            json!({"replsets": "rs0"}),
        ] {
            let odd = cluster(spec.clone(), Some(status));
            let error = super::database("shop", &odd, &[], &[]).unwrap_err();
            assert_eq!(error.name, "mongo");
        }
    }

    #[test]
    fn a_paused_or_stopping_cluster_is_paused_and_sends_an_idle_status() {
        for word in ["paused", "stopping"] {
            let cluster = cluster(
                json!({"replsets": [{"name": "rs0", "size": 1}]}),
                Some(json!({"state": word, "observedGeneration": 2})),
            );
            let db = database("shop", &cluster, &[]);
            assert_eq!(db.state, State::Paused);
            let sent = serde_json::to_value(&db).unwrap();
            assert_eq!(sent["status"]["health"], "idle");
            assert_eq!(sent["status"]["word"], "paused");
            assert_eq!(sent["phase"], word);
        }
    }

    #[test]
    fn an_unknown_state_is_unknown_not_a_guess() {
        let cluster = cluster(
            json!({"replsets": [{"name": "rs0", "size": 1}]}),
            Some(json!({"observedGeneration": 2, "state": "hibernating"})),
        );
        let db = database("shop", &cluster, &[]);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.phase.as_deref(), Some("hibernating"));
    }

    #[test]
    fn a_cluster_that_does_not_read_is_an_error_for_that_object_alone() {
        for spec in [
            json!({"image": "x:1", "replsets": "rs0"}),
            json!({"replsets": [{"name": "rs0"}]}),
            Value::Null,
        ] {
            let odd = cluster(spec, Some(json!({"state": "ready"})));
            let error = super::database("shop", &odd, &[], &[]).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("PerconaServerMongoDB", "mongo")
            );
        }
        let no_spec = object(json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop"},
            "status": {"state": "ready"}
        }));
        assert!(super::database("shop", &no_spec, &[], &[]).is_err());
    }

    #[test]
    fn a_backup_without_status_runs_and_one_that_does_not_read_is_a_run_that_says_so() {
        let cluster = cluster(
            json!({"replsets": [{"name": "rs0", "size": 1}]}),
            Some(
                json!({"state": "ready", "observedGeneration": 2, "replsets": {"rs0": {"ready": 1}}}),
            ),
        );
        let db = database(
            "shop",
            &cluster,
            &[
                backup("fresh", json!({"clusterName": "mongo"}), None),
                backup(
                    "odd",
                    json!({"clusterName": "mongo"}),
                    Some(json!("failed")),
                ),
                backup(
                    "theirs",
                    json!({"clusterName": "other"}),
                    Some(json!("failed")),
                ),
                backup("nobody", json!({}), None),
            ],
        );
        assert_eq!(db.state, State::Ready);
        let runs: Vec<_> = db
            .backups
            .runs
            .iter()
            .map(|r| (r.name.as_str(), r.outcome, r.error.is_some()))
            .collect();
        assert!(
            runs.contains(&("fresh", Outcome::Running, false)),
            "{runs:?}"
        );
        assert!(runs.contains(&("odd", Outcome::Unknown, true)), "{runs:?}");
        assert!(runs.iter().all(|r| r.0 != "theirs"), "{runs:?}");
        assert!(!db.backups.ready);
    }

    #[test]
    fn a_backup_that_names_no_cluster_belongs_to_none() {
        let cluster = object(json!({
            "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop", "generation": 1},
            "spec": {"replsets": [{"name": "rs0", "size": 1}],
                     "backup": {"enabled": true, "storages": {"backups": {"type": "s3"}}}},
            "status": {"state": "ready", "observedGeneration": 1,
                       "replsets": {"rs0": {"ready": 1}},
                       "conditions": [{"type": "PBMReady", "status": "True"}]}
        }));
        let nobody = backup("nobody", json!({}), None);
        let db = database("shop", &cluster, &[nobody]);
        assert!(db.backups.runs.iter().all(|r| r.name != "nobody"));
        assert!(db.backups.ready);
    }

    #[test]
    fn a_newer_operator_with_extra_fields_and_a_new_state_still_reads() {
        let cluster = cluster(
            json!({"image": "x:1", "futureSpec": {"a": 1},
                   "replsets": [{"name": "rs0", "size": 1, "futureReplset": true}]}),
            Some(json!({"observedGeneration": 2, "state": "hibernating", "futureStatus": 1})),
        );
        let backup = backup(
            "now-1",
            json!({"clusterName": "mongo", "futureSpec": 1}),
            Some(json!({"state": "archiving", "futureStatus": 1})),
        );
        let db = database("shop", &cluster, &[backup]);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.phase.as_deref(), Some("hibernating"));
        assert_eq!(db.backups.runs[0].outcome, Outcome::Unknown);
        assert_eq!(db.backups.runs[0].error, None);
    }

    #[test]
    fn the_examples_of_the_pinned_release_read() {
        let example = |yaml: &str| -> DynamicObject { serde_saphyr::from_str(yaml).unwrap() };
        let cluster = example(include_str!(
            "../fixtures/upstream/percona-server-mongodb-operator-v1.23.1/cr.yaml"
        ));
        let backup = example(include_str!(
            "../fixtures/upstream/percona-server-mongodb-operator-v1.23.1/backup.yaml"
        ));
        let db = database("shop", &cluster, &[backup]);
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.members, 3);
        assert_eq!(db.version.as_deref(), Some("8.0.32-14"));
        assert_eq!(db.backups.runs[0].name, "backup1");
        assert_eq!(db.backups.runs[0].error, None);
    }

    #[test]
    fn a_state_gives_no_readiness_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(json!({"state": "ready"}), conditions.as_ref());
            let spec = json!({"replsets": [{"name": "rs0", "size": 1}]});
            let db = database("shop", &cluster(spec, Some(status)), &[]);
            assert_eq!(db.readiness, None, "{readiness:?}");
            assert_eq!(db.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }
}
