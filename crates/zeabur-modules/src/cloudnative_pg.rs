//! CloudNativePG: PostgreSQL base backups the operator takes for each `Cluster`, from its
//! `ScheduledBackup` and `Backup` objects [cnpg-api].
//!
//! A `ScheduledBackup` names its cluster (`spec.cluster.name`) and a six-field cron expression
//! whose first field is seconds, unlike a Kubernetes CronJob's [cnpg-api]; `spec.suspend` pauses
//! it. A `Backup` names its cluster too, and reports `status.phase` [cnpg-phases] with
//! `startedAt`, `stoppedAt` and `error`.
//!
//! CloudNativePG's pods belong to its `Cluster`, not to a Deployment or StatefulSet, so a database
//! is a target of its own here, named after the `Cluster`.
//!
//! # As a database
//!
//! [`database`] reads a `Cluster` as the shared database view: `status.phase` in CloudNativePG's
//! words [cnpg-cluster-phases], `instances` and `readyInstances`, `currentPrimary`, the image, and
//! the application user and database the `initdb` bootstrap made (`app` by default), whose
//! credentials are in the Secret `<cluster>-app` [cnpg-app-secret]. Applications connect through
//! the read-write Service `<cluster>-rw` on port 5432 [cnpg-services]. Each instance's
//! PersistentVolumeClaim is named after the instance (`status.instanceNames`).
//!
//! The kstatus generic rule over the `Cluster`'s conditions decides its state [kstatus-generic],
//! `Ready` among them [cnpg-cluster-phases]; the phase and `phaseReason` are only shown. A
//! hibernated `Cluster` has the condition `cnpg.io/hibernation` `True` [cnpg-hibernation].
//!
//! Backups go through the Barman Cloud plugin: the `Cluster` names the plugin
//! (`barman-cloud.cloudnative-pg.io`) with `isWALArchiver: true` and the `ObjectStore` to use
//! (`parameters.barmanObjectName`), and `ScheduledBackup`s and `Backup`s ask for
//! `method: plugin` [barman-cloud-usage]. The operator's in-tree `barmanObjectStore` is
//! deprecated and removed in 1.32, so Zeabur only writes the plugin's form.
//!
//! # Recovery window
//!
//! A new database can start from any time between the end of the oldest backup in the store and
//! the newest write-ahead log segment there [barman-cloud-api]. The plugin reports the first as
//! the `ObjectStore`'s `status.serverRecoveryWindow.<server>.firstRecoverabilityPoint`, refreshed
//! after each backup and each catalog check. It does not report the second, and the `Cluster`'s
//! own recoverability fields are not set for backup plugins [cnpg-api]. While the `Cluster`'s
//! `ContinuousArchiving` condition is true, PostgreSQL switches to a new segment at least every
//! `archive_timeout` (5 minutes unless the `Cluster` sets it) [cnpg-config], so the archive holds
//! every write older than that. Zeabur offers times up to that lag before now, and none when
//! archiving fails. The new `Cluster` names the time as `recoveryTarget.targetTime` in RFC 3339,
//! and CloudNativePG picks the newest backup that ended before it [cnpg-recovery].
//!
//!
//! After generating, `BTreeMap<String, IntOrString>` is replaced with `BTreeMap<String, Quantity>`
//! (and `pub use crate::Quantity;` added to the generated `prelude`), because the integer of
//! `IntOrString` is 32 bits and a quantity is not.
//!
//! [cnpg-api]: https://cloudnative-pg.io/docs/devel/cloudnative-pg.v1
//! [cnpg-phases]: https://github.com/cloudnative-pg/cloudnative-pg/blob/main/api/v1/backup_types.go
//! [cnpg-cluster-phases]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/api/v1/cluster_types.go
//! [cnpg-app-secret]: https://cloudnative-pg.io/documentation/current/applications/#secrets
//! [cnpg-services]: https://cloudnative-pg.io/documentation/current/service_management/
//! [barman-cloud-usage]: https://cloudnative-pg.io/plugin-barman-cloud/docs/usage/
//! [barman-cloud-api]: https://github.com/cloudnative-pg/plugin-barman-cloud/blob/v0.15.1/api/v1/objectstore_types.go
//! [cnpg-config]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/pkg/postgres/configuration.go
//! [cnpg-recovery]: https://cloudnative-pg.io/documentation/current/recovery/
//! [cnpg-hibernation]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/docs/src/declarative_hibernation.md
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;

use k8s_openapi::jiff::Timestamp;
use zeabur_kube::DynamicObject;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};

use self::crd::backups::Backup;
use self::crd::clusters::{
    Cluster, ClusterPlugins, ClusterStatus, ClusterStatusConditions, ClusterStatusConditionsStatus,
};
use self::crd::objectstores::{ObjectStore, ObjectStoreStatusServerRecoveryWindow};
use self::crd::scheduledbackups::ScheduledBackup;
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::databases::{
    self, AppUser, ArchiveFailure, Backups, Connection, Database, Engine, RecoveryWindow, State,
    Store,
};
use crate::{Module, NotReadable, Read, filled, filled_time, try_parsed, wire_name};

/// The module.
pub static MODULE: Module = Module {
    id: "cloudnative-pg",
    component: Some("cloudnative-pg"),
    capability: "postgres",
    reads: &[CLUSTERS, SCHEDULED_BACKUPS, BACKUPS],
    http: &[],
};

/// The Barman Cloud plugin's module: the `ObjectStore`s that say where a `Cluster`'s backups go.
pub static BARMAN_CLOUD: Module = Module {
    id: "barman-cloud",
    component: Some("cloudnative-pg"),
    capability: "postgres",
    reads: &[OBJECT_STORES],
    http: &[],
};

/// `barmancloud.cnpg.io/v1` `ObjectStore`, in the project's namespace.
pub const OBJECT_STORES: Read = Read {
    group: "barmancloud.cnpg.io",
    version: "v1",
    resource: "objectstores",
    kind: "ObjectStore",
};

/// The Barman Cloud plugin's name in a `Cluster`'s `spec.plugins`.
pub const BARMAN_CLOUD_PLUGIN: &str = "barman-cloud.cloudnative-pg.io";

/// `postgresql.cnpg.io/v1` `Cluster`, in the project's namespace.
pub const CLUSTERS: Read = Read {
    group: "postgresql.cnpg.io",
    version: "v1",
    resource: "clusters",
    kind: "Cluster",
};

/// `postgresql.cnpg.io/v1` `ScheduledBackup`, in the project's namespace.
pub const SCHEDULED_BACKUPS: Read = Read {
    group: "postgresql.cnpg.io",
    version: "v1",
    resource: "scheduledbackups",
    kind: "ScheduledBackup",
};

/// `postgresql.cnpg.io/v1` `Backup`, in the project's namespace.
pub const BACKUPS: Read = Read {
    group: "postgresql.cnpg.io",
    version: "v1",
    resource: "backups",
    kind: "Backup",
};

/// The cluster a `ScheduledBackup` or `Backup` is of, as a target.
fn target_named(cluster: &str) -> Option<Target> {
    (!cluster.is_empty()).then(|| Target {
        kind: TargetKind::Database,
        name: cluster.to_owned(),
    })
}

/// The databases (one per `Cluster`), sorted by name.
#[must_use]
pub fn databases(clusters: &[DynamicObject]) -> Vec<Target> {
    let mut out: Vec<Target> = clusters
        .iter()
        .filter_map(|c| c.metadata.name.clone())
        .map(|name| Target {
            kind: TargetKind::Database,
            name,
        })
        .collect();
    out.sort();
    out
}

const HIBERNATION: &str = "cnpg.io/hibernation";

/// The conditions of a `Cluster`, as the kstatus generic rule reads them.
fn generic_status(status: Option<&ClusterStatus>) -> GenericStatus {
    GenericStatus {
        observed_generation: None,
        conditions: status
            .and_then(|s| s.conditions.as_ref())
            .into_iter()
            .flatten()
            .map(|c| Condition {
                type_: c.r#type.clone(),
                status: wire_name(&c.status).unwrap_or_default(),
                reason: Some(c.reason.clone()),
                message: Some(c.message.clone()),
            })
            .collect(),
    }
}

/// The state of a `Cluster` by the kstatus generic rule and its ready instances. A hibernated
/// `Cluster` is paused, and one with a phase but no `Ready` condition yet is progressing.
fn state(cluster: &Cluster, members: i64, ready: i64) -> State {
    let status = generic_status(cluster.status.as_ref());
    if status
        .conditions
        .iter()
        .any(|c| c.type_ == HIBERNATION && c.status == "True")
    {
        return State::Paused;
    }
    let readiness = readiness::generic(&cluster.metadata, &status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => {
            databases::by_members(members, ready)
        }
        Status::Current if cluster.status.as_ref().is_some_and(|s| s.phase.is_some()) => {
            State::Progressing
        }
        Status::Current => State::Unknown,
    }
}

/// The Barman Cloud plugin's entry of this `Cluster`'s `spec.plugins`, when it is enabled.
fn plugin(cluster: &Cluster) -> Option<&ClusterPlugins> {
    cluster
        .spec
        .plugins
        .iter()
        .flatten()
        .find(|p| p.name == BARMAN_CLOUD_PLUGIN && p.enabled != Some(false))
}

/// A parameter of the Barman Cloud plugin's entry.
fn plugin_parameter<'a>(cluster: &'a Cluster, key: &str) -> Option<&'a str> {
    plugin(cluster)?
        .parameters
        .as_ref()?
        .get(key)
        .map(String::as_str)
}

/// The `ObjectStore` this `Cluster` archives to through the Barman Cloud plugin.
fn plugin_store(cluster: &Cluster) -> Option<String> {
    plugin_parameter(cluster, "barmanObjectName").map(str::to_owned)
}

/// A PostgreSQL time setting such as `5min` or `300` (seconds) in seconds.
fn seconds(setting: &str) -> Option<u64> {
    let setting = setting.trim();
    let split = setting
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(setting.len());
    let (number, unit) = setting.split_at(split);
    let number: u64 = number.parse().ok()?;
    let factor = match unit.trim() {
        "" | "s" => 1,
        "min" => 60,
        "h" => 3600,
        "d" => 86_400,
        "ms" => return Some(number.div_ceil(1000)),
        _ => return None,
    };
    number.checked_mul(factor)
}

/// The times a new database can start from: see the module's "Recovery window".
fn recovery_window(cluster: &Cluster, store: Option<&ObjectStore>) -> Option<RecoveryWindow> {
    true_since(cluster, "ContinuousArchiving")?;
    let first = server_window(cluster, store?)?
        .first_recoverability_point
        .as_ref()?
        .parse()
        .ok()?;
    let lag_seconds = cluster
        .spec
        .postgresql
        .as_ref()
        .and_then(|p| p.parameters.as_ref())
        .and_then(|p| filled(p.get("archive_timeout")))
        .map_or(Some(300), |t| seconds(&t))
        .filter(|s| *s > 0)?;
    Some(RecoveryWindow {
        earliest_at: first,
        lag_seconds,
    })
}

/// The `ObjectStore`'s recovery window of the `Cluster`'s server: the plugin's `serverName`, else
/// the `Cluster`'s name.
fn server_window<'a>(
    cluster: &Cluster,
    store: &'a ObjectStore,
) -> Option<&'a ObjectStoreStatusServerRecoveryWindow> {
    let server = plugin_parameter(cluster, "serverName").or(cluster.metadata.name.as_deref())?;
    store
        .status
        .as_ref()?
        .server_recovery_window
        .as_ref()?
        .get(server)
}

/// The store holds a backup of the `Cluster`: its recovery window has a first point or a last
/// successful backup [barman-cloud-api].
fn store_holds_backup(cluster: &Cluster, store: &ObjectStore) -> bool {
    server_window(cluster, store).is_some_and(|w| {
        w.first_recoverability_point.is_some() || w.last_successful_backup_time.is_some()
    })
}

/// The condition `kind` of a `Cluster` with `status`.
fn condition_of<'a>(
    cluster: &'a Cluster,
    kind: &str,
    status: &ClusterStatusConditionsStatus,
) -> Option<&'a ClusterStatusConditions> {
    cluster
        .status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|c| c.r#type == kind && c.status == *status)
}

/// When the condition `kind` last turned true, if it is true.
fn true_since(cluster: &Cluster, kind: &str) -> Option<Timestamp> {
    condition_of(cluster, kind, &ClusterStatusConditionsStatus::True)?
        .last_transition_time
        .parse()
        .ok()
}

/// Archiving fails: `ContinuousArchiving` is `False`, with the operator's message and the
/// destination the `Cluster` archives to. The message is the archiver's exit status; the S3 error
/// itself is only in the plugin's log, which no Kubernetes object carries.
fn archive_failure(cluster: &Cluster, store: Option<&Store>) -> Option<ArchiveFailure> {
    let failing = condition_of(
        cluster,
        "ContinuousArchiving",
        &ClusterStatusConditionsStatus::False,
    )?;
    Some(ArchiveFailure {
        message: Some(failing.message.clone()).filter(|m| !m.is_empty()),
        destination: store.and_then(|s| s.destination.clone()),
        since: failing.last_transition_time.parse().ok(),
    })
}

/// A backup can start: the instances run with the plugin's sidecar. `ContinuousArchiving` is
/// true even without an archiver, so the cluster must also have become ready again after the
/// store was made (the operator restarts the instances to add the sidecar), or have finished a
/// backup since.
fn backups_ready(cluster: &Cluster, store_created: Option<Timestamp>, runs: &[Run]) -> bool {
    let Some(created) = store_created else {
        return true_since(cluster, "ContinuousArchiving").is_some();
    };
    true_since(cluster, "ContinuousArchiving").is_some()
        && (true_since(cluster, "Ready").is_some_and(|t| t > created)
            || runs
                .iter()
                .any(|r| r.outcome == Outcome::Succeeded && r.time().is_some_and(|t| t > created)))
}

fn store(object: &ObjectStore, in_use: bool) -> Store {
    let configuration = &object.spec.configuration;
    Store {
        name: object.metadata.name.clone().unwrap_or_default(),
        destination: filled(Some(&configuration.destination_path)),
        endpoint: filled(configuration.endpoint_url.as_ref()),
        secret: configuration
            .s3_credentials
            .as_ref()
            .and_then(|c| c.secret_access_key.as_ref())
            .and_then(|k| filled(Some(&k.name))),
        region: None,
        retention: filled(object.spec.retention_policy.as_ref()),
        in_use,
    }
}

/// The name Zeabur gives the `ObjectStore` of a database's backups.
#[must_use]
pub fn store_name(cluster: &str) -> String {
    format!("{cluster}-backups")
}

/// Only the Secret CloudNativePG makes has `uri` and the other keys a service reads.
fn app_user(name: &str, own: Option<&str>, username: &str, database: &str) -> Option<AppUser> {
    own.is_none().then(|| AppUser {
        username: username.to_owned(),
        database: Some(database.to_owned()),
        secret: format!("{name}-app"),
        password_key: "password".to_owned(),
    })
}

/// One `Cluster` as a database, with its backups from the namespace's `ObjectStore`s,
/// `ScheduledBackup`s and `Backup`s. Runs are the newest twenty.
///
/// The store is the `ObjectStore` the `Cluster` names; else the one Zeabur names for it
/// ([`store_name`]), not yet in use, so a half-applied setup shows as such.
///
/// The objects are the cluster port's answers, which become typed here; the `Cluster` also stays
/// as read for [`Database::object`], so an edit starts from every field the cluster has.
///
/// # Errors
///
/// When the cluster, or an object store it names, does not read as its kind. Its own backups that
/// do not stay in `backups` as rows marked unreadable.
#[expect(
    clippy::too_many_lines,
    reason = "one object's fields, read top to bottom"
)]
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    stores: &[DynamicObject],
    scheduled: &[DynamicObject],
    backups: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let cluster: Cluster = try_parsed(object)?;
    let name = cluster.metadata.name.clone().unwrap_or_default();
    // Only the stores this cluster names, so another cluster's unreadable one does not hide it.
    let wanted_stores = [Some(store_name(&name)), plugin_store(&cluster)];
    let stores = stores
        .iter()
        .filter(|s| {
            s.metadata
                .name
                .as_ref()
                .is_some_and(|n| wanted_stores.iter().flatten().any(|w| w == n))
        })
        .map(try_parsed)
        .collect::<Result<Vec<ObjectStore>, _>>()?;
    let spec = &cluster.spec;
    let status = cluster.status.as_ref();
    let members = spec.instances;
    let ready = status.and_then(|s| s.ready_instances).unwrap_or(0);
    let phase = filled(status.and_then(|s| s.phase.as_ref()));
    let image =
        filled(status.and_then(|s| s.image.as_ref())).or_else(|| filled(spec.image_name.as_ref()));
    let version = image
        .as_deref()
        .and_then(databases::tag)
        .and_then(|t| t.split('-').next())
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_owned);
    let initdb = spec.bootstrap.as_ref().and_then(|b| b.initdb.as_ref());
    let database =
        filled(initdb.and_then(|i| i.database.as_ref())).unwrap_or_else(|| "app".to_owned());
    let username =
        filled(initdb.and_then(|i| i.owner.as_ref())).unwrap_or_else(|| database.clone());
    let own_secret = initdb
        .and_then(|i| i.secret.as_ref())
        .and_then(|s| filled(Some(&s.name)));
    let app = app_user(&name, own_secret.as_deref(), &username, &database);
    let secret = own_secret.unwrap_or_else(|| format!("{name}-app"));
    let service = filled(status.and_then(|s| s.write_service.as_ref()))
        .unwrap_or_else(|| format!("{name}-rw"));
    let named = |wanted: &str| {
        stores
            .iter()
            .find(|s| s.metadata.name.as_deref() == Some(wanted))
    };
    let store = plugin_store(&cluster).map_or_else(
        || named(&store_name(&name)).map(|s| store(s, false)),
        |wanted| {
            Some(named(&wanted).map_or_else(
                || Store {
                    name: wanted.clone(),
                    destination: None,
                    endpoint: None,
                    secret: None,
                    region: None,
                    retention: None,
                    in_use: true,
                },
                |s| store(s, true),
            ))
        },
    );
    let mut found = all_findings(namespace, scheduled, backups, Some(&name));
    let in_use = plugin_store(&cluster).and_then(|wanted| named(&wanted));
    let has_backup = found.runs.iter().any(Run::stored)
        || in_use.is_some_and(|s| store_holds_backup(&cluster, s));
    newest(&mut found.runs, 20);
    let state = state(&cluster, members, ready);
    let store_created = in_use
        .and_then(|s| s.metadata.creation_timestamp.as_ref())
        .map(|t| t.0);
    let recovery_window = recovery_window(&cluster, in_use);
    let archive_failure = archive_failure(&cluster, store.as_ref());
    Ok(Database {
        origin: zeabur_model::Origin::complete(
            "postgresql.cnpg.io/v1",
            "Cluster",
            Some(namespace),
            &name,
        ),
        engine: Engine::Postgresql,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", CLUSTERS.group, CLUSTERS.version),
        api_group: CLUSTERS.group.to_owned(),
        api_group_version: CLUSTERS.version.to_owned(),
        kind: CLUSTERS.kind.to_owned(),
        resource: CLUSTERS.resource.to_owned(),
        state,
        message: filled(status.and_then(|s| s.phase_reason.as_ref())),
        phase,
        members,
        ready,
        primary: filled(status.and_then(|s| s.current_primary.as_ref())),
        version,
        image,
        storage: filled(spec.storage.as_ref().and_then(|s| s.size.as_ref())),
        storage_class: filled(spec.storage.as_ref().and_then(|s| s.storage_class.as_ref())),
        claims: Vec::new(),
        resources: spec
            .resources
            .as_ref()
            .and_then(|r| serde_json::to_value(r).ok()),
        connection: Connection {
            host: format!("{service}.{namespace}.svc"),
            port: 5432,
            database: Some(database),
            username: Some(username),
            secret,
            username_key: Some("username".to_owned()),
            password_key: "password".to_owned(),
            options: None,
        },
        app,
        backups: Backups {
            ready: state == State::Ready
                && store.as_ref().is_some_and(|s| s.in_use)
                && backups_ready(&cluster, store_created, &found.runs),
            endpoints: store
                .iter()
                .filter(|s| s.destination.is_some())
                .map(|s| s.endpoint.clone())
                .collect(),
            store,
            schedules: found.schedules,
            runs: found.runs,
            stored: has_backup,
            recovery_window,
            archive_failure,
        },
        created_at: cluster.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(object),
        unmanaged: false,
        unreadable: None,
        name,
    })
}

/// What CloudNativePG's objects of one namespace say about its databases. Runs are the newest
/// ten.
///
/// An object that does not read as its kind stays as a row marked unreadable with the reason: it
/// covers no database, and no run of it counts as a backup.
#[must_use]
pub fn findings(
    namespace: &str,
    scheduled: &[DynamicObject],
    backups: &[DynamicObject],
) -> Findings {
    let mut out = all_findings(namespace, scheduled, backups, None);
    newest(&mut out.runs, 10);
    out
}

/// The cluster `object` is for, from its raw `spec.cluster.name`: an object that does not parse
/// can still say whose it is.
fn cluster_of(object: &DynamicObject) -> Option<&str> {
    object
        .data
        .pointer("/spec/cluster/name")
        .and_then(serde_json::Value::as_str)
}

/// Every schedule and run, of `only` cluster when given; the runs unsorted. An object that names
/// no cluster might be any cluster's: it stays, and does not read, so it is unreadable for each.
fn all_findings(
    namespace: &str,
    scheduled: &[DynamicObject],
    backups: &[DynamicObject],
    only: Option<&str>,
) -> Findings {
    let mut out = Findings::default();
    for object in scheduled
        .iter()
        .filter(|o| only.is_none() || cluster_of(o).is_none_or(|c| Some(c) == only))
    {
        let object_name = object.metadata.name.as_deref().unwrap_or_default();
        let link = Some(SCHEDULED_BACKUPS.object(namespace, object_name));
        let schedule = match try_parsed::<ScheduledBackup>(object) {
            Ok(schedule) => schedule,
            Err(error) => {
                out.schedules.push(Schedule {
                    object: link,
                    name: format!("{namespace}/{object_name}"),
                    provider: MODULE.id.to_owned(),
                    targets: cluster_of(object)
                        .and_then(target_named)
                        .into_iter()
                        .collect(),
                    unreadable: Some(error.to_string()),
                    ..Schedule::default()
                });
                continue;
            }
        };
        let (Some(cron), Some(target)) = (
            filled(Some(&schedule.spec.schedule)),
            target_named(&schedule.spec.cluster.name),
        ) else {
            continue;
        };
        out.schedules.push(Schedule {
            object: link,
            name: format!("{namespace}/{object_name}"),
            provider: MODULE.id.to_owned(),
            cron,
            paused: schedule.spec.suspend.unwrap_or(false),
            targets: vec![target],
            note: None,
            ..Schedule::default()
        });
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for object in backups
        .iter()
        .filter(|o| only.is_none() || cluster_of(o).is_none_or(|c| Some(c) == only))
    {
        let object_name = object.metadata.name.clone().unwrap_or_default();
        let link = Some(BACKUPS.object(namespace, &object_name));
        let backup = match try_parsed::<Backup>(object) {
            Ok(backup) => backup,
            Err(error) => {
                out.runs.push(Run {
                    name: object_name,
                    provider: MODULE.id.to_owned(),
                    targets: cluster_of(object)
                        .and_then(target_named)
                        .into_iter()
                        .collect(),
                    outcome: Outcome::Unknown,
                    started_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
                    finished_at: None,
                    message: None,
                    restore_from: None,
                    object: link,
                    unreadable: Some(error.to_string()),
                });
                continue;
            }
        };
        let Some(target) = target_named(&backup.spec.cluster.name) else {
            continue;
        };
        let status = backup.status.as_ref();
        let outcome = match status.and_then(|s| s.phase.as_deref()) {
            Some("completed") => Outcome::Succeeded,
            Some("failed" | "walArchivingFailing" | "invalid backup definition") => Outcome::Failed,
            Some("pending" | "started" | "running" | "finalizing") => Outcome::Running,
            _ => Outcome::Unknown,
        };
        out.runs.push(Run {
            name: object_name,
            provider: MODULE.id.to_owned(),
            targets: vec![target],
            outcome,
            started_at: filled_time(status.and_then(|s| s.started_at.as_ref())),
            finished_at: filled_time(status.and_then(|s| s.stopped_at.as_ref())),
            message: filled(status.and_then(|s| s.error.as_ref())),
            restore_from: (outcome == Outcome::Succeeded)
                .then(|| filled(status.and_then(|s| s.backup_id.as_ref())))
                .flatten(),
            object: link,
            unreadable: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(
        namespace: &str,
        object: &DynamicObject,
        stores: &[DynamicObject],
        scheduled: &[DynamicObject],
        backups: &[DynamicObject],
    ) -> Database {
        super::database(namespace, object, stores, scheduled, backups).unwrap()
    }

    fn object(value: serde_json::Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn each_schedule_and_run_names_its_own_object() {
        use crate::backups::ObjectLink;
        let schedule = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "db"}}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "db"}}
        }));
        let found = findings("shop", &[schedule], &[backup]);
        assert_eq!(
            found.schedules[0].object,
            Some(ObjectLink {
                namespace: "shop".to_owned(),
                group: "postgresql.cnpg.io".to_owned(),
                version: "v1".to_owned(),
                resource: "scheduledbackups".to_owned(),
                name: "nightly".to_owned(),
            })
        );
        assert_eq!(
            found.runs[0].object,
            Some(ObjectLink {
                namespace: "shop".to_owned(),
                group: "postgresql.cnpg.io".to_owned(),
                version: "v1".to_owned(),
                resource: "backups".to_owned(),
                name: "nightly-1".to_owned(),
            })
        );
    }

    #[test]
    fn a_suspended_schedule_and_a_completed_backup() {
        let schedule = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
            "metadata": {"name": "daily", "namespace": "shop"},
            "spec": {"schedule": "0 0 2 * * *", "cluster": {"name": "pg"}, "suspend": true}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "daily-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "pg"}},
            "status": {"phase": "completed", "startedAt": "2026-10-14T02:00:00Z", "stoppedAt": "2026-10-14T02:05:00Z"}
        }));
        let found = findings("shop", &[schedule], &[backup]);
        assert!(found.schedules[0].paused);
        assert_eq!(found.schedules[0].targets[0].name, "pg");
        assert_eq!(found.runs[0].outcome, Outcome::Succeeded);
    }

    #[test]
    fn a_healthy_cluster_with_its_plugin_store_and_its_own_backups() {
        let pg = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {
                "instances": 2,
                "storage": {"size": "5Gi", "storageClass": "longhorn"},
                "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                             "parameters": {"barmanObjectName": "pg-backups"}}]
            },
            "status": {
                "phase": "Cluster in healthy state", "readyInstances": 2, "currentPrimary": "pg-1",
                "image": "ghcr.io/cloudnative-pg/postgresql:18-standard-trixie",
                "instanceNames": ["pg-1", "pg-2"],
                "conditions": [
                    {"type": "ContinuousArchiving", "status": "True", "message": "", "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:32Z"},
                    {"type": "Ready", "status": "True", "message": "", "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:41Z"}
                ]
            },
        }));
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop",
                         "creationTimestamp": "2026-10-22T16:02:24Z"},
            "spec": {"retentionPolicy": "30d", "configuration": {
                "destinationPath": "s3://bucket/shop", "endpointURL": "http://s3:8333",
                "s3Credentials": {"secretAccessKey": {"name": "pg-backups-s3", "key": "secret"}}}}
        }));
        let other = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "other-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "other"}}, "status": {"phase": "completed"}
        }));
        let mine = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "pg"}}, "status": {"phase": "running"}
        }));
        let db = database("shop", &pg, &[store], &[], &[other, mine]);
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.version.as_deref(), Some("18"));
        assert!(db.object.get("status").is_none());
        assert_eq!(db.object["spec"]["instances"], 2);
        assert_eq!(db.primary.as_deref(), Some("pg-1"));
        assert_eq!(db.storage_class.as_deref(), Some("longhorn"));
        assert_eq!(db.connection.host, "pg-rw.shop.svc");
        assert_eq!(db.connection.secret, "pg-app");
        assert_eq!(db.connection.username.as_deref(), Some("app"));
        assert_eq!(
            db.app
                .as_ref()
                .map(|a| (a.secret.as_str(), a.database.as_deref())),
            Some(("pg-app", Some("app")))
        );
        let store = db.backups.store.unwrap();
        assert!(store.in_use);
        assert_eq!(store.retention.as_deref(), Some("30d"));
        assert_eq!(store.secret.as_deref(), Some("pg-backups-s3"));
        assert_eq!(db.backups.runs.len(), 1);
        assert_eq!(db.backups.runs[0].outcome, Outcome::Running);
        assert!(db.backups.ready);
        assert_eq!(db.backups.endpoints, [Some("http://s3:8333".to_owned())]);

        // An ObjectStore that could not be read: where the backups are is not known.
        let unread = database("shop", &pg, &[], &[], &[]);
        assert_eq!(unread.backups.endpoints, []);

        // Before the operator restarts the instances, archiving reads true without an archiver.
        let mut before = pg;
        before.data["status"]["conditions"][1]["lastTransitionTime"] =
            serde_json::json!("2026-10-22T16:02:02Z");
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop",
                         "creationTimestamp": "2026-10-22T16:02:24Z"},
            "spec": {"configuration": {"destinationPath": "s3://b/p"}},
        }));
        let db = database("shop", &before, std::slice::from_ref(&store), &[], &[]);
        assert!(!db.backups.ready);
        let done = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-2", "namespace": "shop"},
            "spec": {"cluster": {"name": "pg"}},
            "status": {"phase": "completed", "stoppedAt": "2026-10-22T17:00:00Z"}
        }));
        assert!(
            database("shop", &before, &[store], &[], &[done])
                .backups
                .ready
        );
    }

    #[test]
    fn the_recovery_window_starts_at_the_stores_first_point_and_needs_working_archiving() {
        let cluster = |parameters: serde_json::Value, archiving: &str| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1, "postgresql": {"parameters": parameters},
                         "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": "pg-backups",
                                                     "serverName": "pg-v2"}}]},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                           "conditions": [{"type": "ContinuousArchiving", "status": archiving, "message": "",
                                           "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:32Z"}]}
            }))
        };
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop"},
            "spec": {"configuration": {"destinationPath": "s3://b/p"}},
            "status": {"serverRecoveryWindow": {
                "pg": {"firstRecoverabilityPoint": "2026-10-01T03:00:00Z"},
                "pg-v2": {"firstRecoverabilityPoint": "2026-10-20T03:05:00Z",
                          "lastSuccessfulBackupTime": "2026-10-22T03:05:00Z"}}}
        }));
        let window = |pg: &DynamicObject| {
            database("shop", pg, std::slice::from_ref(&store), &[], &[])
                .backups
                .recovery_window
                .map(|w| (w.earliest_at, w.lag_seconds))
        };
        let first: Timestamp = "2026-10-20T03:05:00Z".parse().unwrap();
        let cases = [
            (
                "default archive_timeout",
                serde_json::json!({}),
                "True",
                Some((first, 300)),
            ),
            (
                "its own archive_timeout",
                serde_json::json!({"archive_timeout": "1h"}),
                "True",
                Some((first, 3600)),
            ),
            (
                "archive_timeout in seconds",
                serde_json::json!({"archive_timeout": "90"}),
                "True",
                Some((first, 90)),
            ),
            (
                "no archive_timeout",
                serde_json::json!({"archive_timeout": "0"}),
                "True",
                None,
            ),
            ("archiving fails", serde_json::json!({}), "False", None),
        ];
        for (case, parameters, archiving, want) in cases {
            assert_eq!(window(&cluster(parameters, archiving)), want, "{case}");
        }
    }

    #[test]
    fn failing_archiving_carries_the_operators_message_and_is_not_starting() {
        let cluster = |condition: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1, "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": "pg-backups"}}]},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                           "conditions": [condition,
                                          {"type": "Ready", "status": "True", "message": "",
                                           "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:41Z"}]}
            }))
        };
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop"},
            "spec": {"configuration": {"destinationPath": "s3://bucket/shop"}},
        }));
        let backups = |condition| {
            database(
                "shop",
                &cluster(condition),
                std::slice::from_ref(&store),
                &[],
                &[],
            )
            .backups
        };

        let message = "unexpected failure invoking barman-cloud-wal-archive: exit status 4";
        let failing = backups(serde_json::json!({
            "type": "ContinuousArchiving", "status": "False", "message": message,
            "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:32Z"
        }));
        assert!(!failing.ready);
        assert_eq!(
            failing.archive_failure,
            Some(ArchiveFailure {
                message: Some(message.to_owned()),
                destination: Some("s3://bucket/shop".to_owned()),
                since: Some("2026-10-22T16:02:32Z".parse().unwrap()),
            })
        );

        let working = backups(serde_json::json!({
            "type": "ContinuousArchiving", "status": "True", "message": "",
            "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:32Z"
        }));
        assert!(working.ready);
        assert_eq!(working.archive_failure, None);

        let unreported = backups(
            serde_json::json!({"type": "Other", "status": "True", "reason": "r", "message": "", "lastTransitionTime": "2026-10-22T16:02:32Z"}),
        );
        assert!(!unreported.ready);
        assert_eq!(unreported.archive_failure, None);
    }

    #[test]
    fn conditions_and_ready_instances_decide_the_state() {
        let cluster = |status: serde_json::Value| {
            try_parsed::<Cluster>(&object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 3},
                "status": status
            })))
            .unwrap()
        };
        let condition = |kind: &str, status: &str| {
            serde_json::json!({"type": kind, "status": status, "reason": "Reason",
                "message": "", "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:02Z"})
        };
        let ready = |status: &str| condition("Ready", status);
        let healthy = cluster(serde_json::json!({
            "phase": "Cluster in healthy state", "conditions": [ready("True")]
        }));
        assert_eq!(state(&healthy, 3, 2), State::Degraded);
        let unrecoverable = cluster(serde_json::json!({
            "phase": "Cluster is unrecoverable and needs manual intervention",
            "conditions": [ready("False")]
        }));
        assert_eq!(state(&unrecoverable, 3, 0), State::Progressing);
        let hibernated = cluster(serde_json::json!({
            "phase": "Cluster in healthy state",
            "conditions": [ready("False"), condition("cnpg.io/hibernation", "True")]
        }));
        assert_eq!(state(&hibernated, 3, 0), State::Paused);
        let setting_up = cluster(serde_json::json!({"phase": "Setting up primary"}));
        assert_eq!(state(&setting_up, 3, 0), State::Progressing);
        assert_eq!(state(&cluster(serde_json::json!({})), 3, 0), State::Unknown);
    }

    #[test]
    fn a_store_not_yet_named_by_the_cluster_is_shown_not_in_use() {
        let pg = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1}
        }));
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop"},
            "spec": {"configuration": {"destinationPath": "s3://b/p"}}
        }));
        let db = database("shop", &pg, &[store], &[], &[]);
        assert_eq!(db.state, State::Unknown);
        assert!(!db.backups.ready);
        assert!(!db.backups.store.unwrap().in_use);
    }

    #[test]
    fn a_disabled_plugin_entry_leaves_its_store_not_in_use() {
        let pg = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1, "plugins": [{
                "name": "barman-cloud.cloudnative-pg.io", "enabled": false, "isWALArchiver": true,
                "parameters": {"barmanObjectName": "pg-backups", "serverName": "pg-v2"}}]}
        }));
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop"},
            "spec": {"configuration": {"destinationPath": "s3://b/p"}}
        }));
        let db = database("shop", &pg, &[store], &[], &[]);
        let store = db.backups.store.unwrap();
        assert_eq!(store.name, "pg-backups");
        assert!(!store.in_use);
    }

    #[test]
    fn a_backup_older_than_the_runs_shown_or_only_in_the_store_is_still_stored() {
        let pg = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1, "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                  "parameters": {"barmanObjectName": "pg-backups"}}]}
        }));
        let run = |n: u32, phase: &str| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                "metadata": {"name": format!("pg-{n}"), "namespace": "shop"},
                "spec": {"cluster": {"name": "pg"}},
                "status": {"phase": phase,
                           "stoppedAt": format!("2026-10-{:02}T03:00:00Z", n)}
            }))
        };
        let mut runs: Vec<DynamicObject> = (2..=25).map(|n| run(n, "failed")).collect();
        runs.push(run(1, "completed"));
        let store = |status: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                "metadata": {"name": "pg-backups", "namespace": "shop"},
                "spec": {"configuration": {"destinationPath": "s3://b/p"}},
                "status": status
            }))
        };
        let empty = store(serde_json::json!({}));
        let db = database("shop", &pg, std::slice::from_ref(&empty), &[], &runs);
        assert_eq!(db.backups.runs.len(), 20);
        assert!(db.backups.runs.iter().all(|r| r.outcome == Outcome::Failed));
        assert!(db.backups.stored);

        let failed: Vec<DynamicObject> = (2..=25).map(|n| run(n, "failed")).collect();
        assert!(
            !database("shop", &pg, std::slice::from_ref(&empty), &[], &failed)
                .backups
                .stored
        );
        let holding = store(serde_json::json!({"serverRecoveryWindow": {
            "pg": {"lastSuccessfulBackupTime": "2026-09-01T03:00:00Z"}}}));
        assert!(database("shop", &pg, &[holding], &[], &[]).backups.stored);
        let other_server = store(serde_json::json!({"serverRecoveryWindow": {
            "pg-old": {"firstRecoverabilityPoint": "2026-09-01T03:00:00Z"}}}));
        assert!(
            !database("shop", &pg, &[other_server], &[], &[])
                .backups
                .stored
        );
    }

    #[test]
    fn an_unreadable_backup_stays_as_a_row_that_counts_for_nothing() {
        let broken = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "odd", "namespace": "shop"},
            "spec": {"cluster": {"name": "db"}, "method": 3}
        }));
        let good = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "fine", "namespace": "shop"},
            "spec": {"cluster": {"name": "db"}},
            "status": {"phase": "completed", "backupId": "20261201T000000"}
        }));
        let found = findings("shop", &[], &[broken, good]);
        let odd = found.runs.iter().find(|r| r.name == "odd").unwrap();
        assert!(odd.unreadable.is_some());
        assert_eq!(odd.targets, vec![target_named("db").unwrap()]);
        assert!(!odd.stored());
        assert_eq!(found.runs.iter().filter(|r| r.stored()).count(), 1);
    }

    #[test]
    fn a_database_whose_only_schedule_is_unreadable_is_not_reported_as_unscheduled() {
        let broken = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"cluster": {"name": "db"}, "schedule": 5}
        }));
        let broken_run = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "odd", "namespace": "shop"},
            "spec": {"cluster": {"name": "db"}, "method": 3}
        }));
        let found = findings("shop", &[broken], &[broken_run]);
        let targets = [target_named("db").unwrap(), target_named("other").unwrap()];
        let covered = crate::backups::coverage(&targets, &[found]);
        assert_eq!(covered[0].scheduled_by, Vec::<String>::new());
        assert!(covered[0].last_run.is_none());
        assert_eq!(
            covered[0].unreadable,
            ["cloudnative-pg:shop/nightly", "cloudnative-pg:odd"]
        );
        let gaps = crate::backups::unscheduled(&covered);
        assert_eq!(
            gaps.iter()
                .map(|c| c.target.name.as_str())
                .collect::<Vec<_>>(),
            ["other"]
        );
    }

    fn nameless_again() -> DynamicObject {
        object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "lost", "namespace": "shop"},
            "spec": {}
        }))
    }

    #[test]
    fn a_backup_naming_no_cluster_is_unreadable_for_every_database() {
        let nameless = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "lost", "namespace": "shop"},
            "spec": {}
        }));
        let found = all_findings("shop", &[], std::slice::from_ref(&nameless), Some("db"));
        assert_eq!(found.runs.len(), 1);
        assert!(found.runs[0].unreadable.is_some());
        let covered = crate::backups::coverage(
            &[target_named("db").unwrap()],
            &[findings("shop", &[], &[nameless])],
        );
        assert_eq!(covered[0].unreadable, ["cloudnative-pg:lost"]);
        assert_eq!(crate::backups::unscheduled(&covered).len(), 0);
        let claim = Target {
            kind: TargetKind::Volume,
            name: "data".to_owned(),
        };
        let volume =
            crate::backups::coverage(&[claim], &[findings("shop", &[], &[nameless_again()])]);
        assert_eq!(volume[0].unreadable, Vec::<String>::new());
        assert_eq!(crate::backups::unscheduled(&volume).len(), 1);
    }

    #[test]
    fn a_cluster_that_does_not_match_its_definition_is_not_readable() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop"}, "spec": {}
        }));
        let error = super::database("shop", &cluster, &[], &[], &[]).unwrap_err();
        assert_eq!(
            (error.kind.as_str(), error.name.as_str()),
            ("Cluster", "db")
        );
    }

    #[test]
    fn another_clusters_unreadable_store_does_not_hide_this_one() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop"}, "spec": {"instances": 1}
        }));
        let other = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "theirs-backups", "namespace": "shop"}, "spec": {}
        }));
        assert!(super::database("shop", &cluster, &[other], &[], &[]).is_ok());
    }
}
