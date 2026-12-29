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
//! `Ready` among them, and so does the phase of a `Cluster` that can't recover by itself, which
//! `Ready` doesn't tell from one that starts [cnpg-cluster-phases]. `phaseReason` is only shown. A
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
//! every write older than that. Zeabur offers times up to that lag before now. When archiving
//! fails, the condition turns false at the first segment that did not arrive, and the segments
//! before it stay in the store: the times end that lag before the failure.
//!
//! No object of the operator says where a backup is. Zeabur writes it into the plugin parameters of
//! the backups it sets up (see `writes`). The times above need the newest backup to be where the
//! `ObjectStore` points. A backup that records no place is there in two cases. Otherwise its place
//! is not known, and it is not restored.
//!
//! - It began after the last write to the `ObjectStore`.
//! - The newest backup is there, and this one is not older than the oldest one there
//!   (`firstRecoverabilityPoint`). The plugin deletes the `Backup`s that it does not find where the
//!   `ObjectStore` points, by default every half hour [barman-cloud-maintenance]. So a write that
//!   changed only how long backups are kept hides the earlier ones until the next backup.
//!
//! No object says whether a segment is missing in the middle. A failure that ends leaves no gap by
//! itself: PostgreSQL keeps a segment and tries again until it is archived [pg-archiving]. Three
//! events can leave one:
//!
//! - Another instance becomes the primary (`status.currentPrimaryTimestamp`). The old primary
//!   archives what it still has only when it starts again [cnpg-startup].
//! - Backups are turned off and on. With no archiver enabled, CloudNativePG reports success for a
//!   segment it archives nowhere [cnpg-archiver], and the condition stays true. Zeabur turns the
//!   plugin on and resumes the `ScheduledBackup` in one change, so the last write of that object
//!   says when. A new hour for the backups counts too, as the object does not say which field
//!   changed. A plugin that another tool turned off and on is not seen.
//! - The `ObjectStore` points to another place and back. The segments of the time between are in
//!   the other place. A write that changed only how long backups are kept counts too.
//!
//! A base backup waits for its own segments. The API has one gap. Restores by time stop
//! one archive timeout before the first event and resume after a backup that began after
//! the last event. This can omit usable times between events. The new
//! `Cluster` names the time as `recoveryTarget.targetTime` in RFC 3339. CloudNativePG picks the
//! newest backup that ended before it [cnpg-recovery].
//!
//! [cnpg-api]: https://cloudnative-pg.io/docs/devel/cloudnative-pg.v1
//! [cnpg-phases]: https://github.com/cloudnative-pg/cloudnative-pg/blob/main/api/v1/backup_types.go
//! [cnpg-cluster-phases]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.31.0/api/v1/cluster_types.go
//! [cnpg-app-secret]: https://cloudnative-pg.io/documentation/current/applications/#secrets
//! [cnpg-services]: https://cloudnative-pg.io/documentation/current/service_management/
//! [barman-cloud-usage]: https://cloudnative-pg.io/plugin-barman-cloud/docs/usage/
//! [barman-cloud-api]: https://github.com/cloudnative-pg/plugin-barman-cloud/blob/v0.15.1/api/v1/objectstore_types.go
//! [barman-cloud-maintenance]: https://github.com/cloudnative-pg/plugin-barman-cloud/blob/v0.15.1/internal/cnpgi/instance/retention.go
//! [cnpg-archiver]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/pkg/management/postgres/archiver/archiver.go
//! [cnpg-startup]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/internal/management/controller/instance_startup.go
//! [pg-archiving]: https://www.postgresql.org/docs/18/continuous-archiving.html
//! [cnpg-config]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/pkg/postgres/configuration.go
//! [cnpg-recovery]: https://cloudnative-pg.io/documentation/current/recovery/
//! [cnpg-hibernation]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/docs/src/declarative_hibernation.md
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;
pub mod writes;

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::Status as ApiStatus;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};

use self::crd::{
    Backup, BackupPhase, Cluster, ClusterImageCatalogSpec, ClusterSpec, ClusterStatus,
    ConditionStatus, ObjectStore, ScheduledBackup,
};
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, stored_and_newest};
use crate::database_standing::Standing;
use crate::databases::{
    self, AppUser, ArchiveBreak, ArchiveBreakReason, ArchiveFailure, Backups, Connection, Database,
    Engine, RecoveryWindow, State, Store,
};
use crate::{Module, Read, filled, try_parsed};

/// The `apiVersion` of CloudNativePG's kinds, named in a gap.
const OPERATOR: &str = "postgresql.cnpg.io/v1";

/// The `apiVersion` of the plugin's `ObjectStore`, named in a gap.
const PLUGIN: &str = "barmancloud.cnpg.io/v1";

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

/// `postgresql.cnpg.io/v1` `ClusterImageCatalog`, cluster-scoped; the CloudNativePG component has
/// one.
pub const CLUSTER_IMAGE_CATALOGS: Read = Read {
    group: "postgresql.cnpg.io",
    version: "v1",
    resource: "clusterimagecatalogs",
    kind: "ClusterImageCatalog",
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
        engine: Some(Engine::Postgresql),
    })
}

/// The databases (one per `Cluster`), sorted by name.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); only names are read.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`); only names are read"
)]
pub fn databases(clusters: &[DynamicObject]) -> Vec<Target> {
    let mut out: Vec<Target> = clusters
        .iter()
        .filter_map(|c| c.metadata.name.clone())
        .map(|name| Target {
            kind: TargetKind::Database,
            name,
            engine: Some(Engine::Postgresql),
        })
        .collect();
    out.sort();
    out
}

const HIBERNATION: &str = "cnpg.io/hibernation";

/// The conditions of a `Cluster`, as the kstatus generic rule reads them.
fn generic_status(conditions: &[crd::Condition]) -> GenericStatus {
    GenericStatus {
        observed_generation: None,
        conditions: conditions
            .iter()
            .map(|c| Condition {
                type_: c.kind.clone(),
                status: c.status.as_str().to_owned(),
                reason: Some(c.reason.clone().unwrap_or_default()),
                message: Some(c.message.clone().unwrap_or_default()),
                ..Condition::default()
            })
            .collect(),
    }
}

/// `PhaseUnrecoverable`: a Job of an instance failed, a container of its bootstrap keeps failing,
/// or no Pod is active. CloudNativePG takes it back when that ends [cnpg-unrecoverable].
///
/// [cnpg-unrecoverable]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.31.0/internal/controller/cluster_controller.go
const UNRECOVERABLE: &str = "Cluster is unrecoverable and needs manual intervention";

/// The state of a `Cluster` by the kstatus generic rule and its ready instances. A hibernated
/// `Cluster` is paused. CloudNativePG sets `Ready`, so a `Cluster` without it, or with no status
/// at all, is not reconciled yet: it is progressing. In the phase [`UNRECOVERABLE`] it has failed.
fn state(
    metadata: &ObjectMeta,
    conditions: &[crd::Condition],
    phase: Option<&str>,
    members: i64,
    ready: i64,
) -> State {
    if conditions
        .iter()
        .any(|c| c.kind == HIBERNATION && c.status == ConditionStatus::True)
    {
        return State::Paused;
    }
    if phase == Some(UNRECOVERABLE) {
        return State::Failed;
    }
    let readiness = readiness::generic(metadata, &generic_status(conditions)).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::Current if readiness.reason == Reason::Ready => {
            databases::by_members(members, ready)
        }
        Status::InProgress | Status::Current => State::Progressing,
    }
}

/// The Barman Cloud plugin as a `Cluster` sets it up.
struct Barman {
    /// `parameters.barmanObjectName`: the `ObjectStore` the `Cluster` archives to.
    store: Option<String>,
    /// `parameters.serverName`: the server the plugin names its backups after.
    server: Option<String>,
}

/// The Barman Cloud plugin's entry of this `Cluster`'s `spec.plugins`, when it is enabled.
fn barman(spec: &ClusterSpec) -> Option<Barman> {
    let plugin = spec
        .plugins
        .iter()
        .find(|p| p.name == BARMAN_CLOUD_PLUGIN && p.enabled != Some(false))?;
    let parameter = |key: &str| plugin.parameters.get(key).cloned();
    Some(Barman {
        store: parameter("barmanObjectName"),
        server: parameter("serverName"),
    })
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

/// An `ObjectStore` of the `Cluster`'s namespace, as read.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
struct StoreRead<'a> {
    object: &'a DynamicObject,
    store: ObjectStore,
}

impl StoreRead<'_> {
    fn name(&self) -> &str {
        self.object.metadata.name.as_deref().unwrap_or_default()
    }

    /// The recovery window of `server`, from the plugin's `status.serverRecoveryWindow`.
    fn window(&self, server: &str) -> Option<&crd::RecoveryWindow> {
        self.store
            .status
            .as_ref()?
            .server_recovery_window
            .get(server)
    }
}

/// When `object` was last written after it was made.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`)"
)]
fn changed(object: &DynamicObject) -> Option<Timestamp> {
    let made = object.metadata.creation_timestamp.as_ref().map(|t| t.0);
    databases::last_write(&object.metadata).filter(|time| made.is_none_or(|made| *time > made))
}

fn archive_break(
    first: Timestamp,
    promoted: Timestamp,
    changes: impl Iterator<Item = Timestamp>,
    runs: &[Run],
) -> Option<ArchiveBreak> {
    let mut events = changes.chain([promoted]).filter(|at| *at > first);
    let start = events.next()?;
    let (at, last) = events.fold((start, start), |(lo, hi), event| {
        (lo.min(event), hi.max(event))
    });
    Some(ArchiveBreak {
        reason: if at == promoted {
            ArchiveBreakReason::PrimaryChanged
        } else {
            ArchiveBreakReason::ScheduleChanged
        },
        at,
        complete_from: first_backup_after(last, runs),
    })
}

/// When the first backup that started after `at` finished.
fn first_backup_after(at: Timestamp, runs: &[Run]) -> Option<Timestamp> {
    runs.iter()
        .filter(|r| r.outcome == Outcome::Succeeded && r.restore_from.is_some())
        .filter(|r| r.started_at.is_some_and(|t| t > at))
        .filter_map(|r| r.finished_at)
        .min()
}

/// What the recovery window of one `Cluster` is read from.
struct Archive<'a> {
    name: &'a str,
    server: &'a str,
    spec: &'a ClusterSpec,
    status: &'a ClusterStatus,
    store: Option<&'a StoreRead<'a>>,
    /// Every backup of the cluster.
    runs: &'a [Run],
}

/// The times a new database can start from: see the module's "Recovery window".
fn recovery_window(
    archive: &Archive<'_>,
    changes: impl Iterator<Item = Timestamp>,
    errors: &mut Vec<ApiStatus>,
) -> Option<RecoveryWindow> {
    let &Archive {
        name,
        server,
        spec,
        status,
        store,
        runs,
    } = archive;
    let archiving = status
        .conditions
        .iter()
        .find(|c| c.kind == "ContinuousArchiving")?;
    let stopped_at = match archiving.status {
        ConditionStatus::True => None,
        ConditionStatus::False => Some(archiving.last_transition_time.0),
        ConditionStatus::Unknown => return None,
    };
    let first = store?
        .window(server)?
        .first_recoverability_point
        .as_ref()?
        .0;
    let archive_timeout = spec
        .postgresql
        .as_ref()
        .and_then(|p| filled(p.parameters.get("archive_timeout")));
    let lag_seconds = archive_timeout
        .map_or(Some(300), |setting| {
            let lag = seconds(&setting);
            if lag.is_none() {
                errors.push(ApiStatus::invalid_field(
                    OPERATOR,
                    "Cluster",
                    name,
                    "spec.postgresql.parameters.archive_timeout",
                    &format!("{setting:?} is not a time"),
                ));
            }
            lag
        })
        .filter(|s| *s > 0)?;
    let promoted = filled(status.current_primary_timestamp.as_ref())?;
    let Ok(promoted) = promoted.parse() else {
        errors.push(ApiStatus::invalid_field(
            OPERATOR,
            "Cluster",
            name,
            "status.currentPrimaryTimestamp",
            &format!("{promoted:?} is not a time"),
        ));
        return None;
    };
    let archive_break = archive_break(first, promoted, changes, runs);
    Some(RecoveryWindow {
        earliest_at: Some(first),
        lag_seconds,
        stopped_at,
        archive_break,
    })
}

/// The store holds a backup of the `Cluster`: its recovery window has a first point or a last
/// successful backup [barman-cloud-api].
fn store_holds_backup(server: &str, store: &StoreRead<'_>) -> bool {
    store.window(server).is_some_and(|w| {
        w.first_recoverability_point.is_some() || w.last_successful_backup_time.is_some()
    })
}

/// The condition `kind` of a `Cluster` with `status`.
fn condition_of<'a>(
    conditions: &'a [crd::Condition],
    kind: &str,
    status: ConditionStatus,
) -> Option<&'a crd::Condition> {
    conditions
        .iter()
        .find(|c| c.kind == kind && c.status == status)
}

/// When the condition `kind` last turned true, if it is true.
fn true_since(conditions: &[crd::Condition], kind: &str) -> Option<Timestamp> {
    condition_of(conditions, kind, ConditionStatus::True).map(|c| c.last_transition_time.0)
}

/// Archiving fails: `ContinuousArchiving` is `False`, with the operator's message and the
/// destination the `Cluster` archives to. The message is the archiver's exit status; the S3 error
/// itself is only in the plugin's log, which no Kubernetes object carries.
fn archive_failure(conditions: &[crd::Condition], store: Option<&Store>) -> Option<ArchiveFailure> {
    let failing = condition_of(conditions, "ContinuousArchiving", ConditionStatus::False)?;
    Some(ArchiveFailure {
        message: filled(failing.message.as_ref()),
        destination: store.and_then(|s| s.destination.clone()),
        since: Some(failing.last_transition_time.0),
    })
}

/// A backup can start: the instances run with the plugin's sidecar. `ContinuousArchiving` is
/// true even without an archiver, so the cluster must also have become ready again after the
/// store was made (the operator restarts the instances to add the sidecar), or have finished a
/// backup since.
fn backups_ready(
    conditions: &[crd::Condition],
    store_created: Option<Timestamp>,
    runs: &[Run],
) -> bool {
    let Some(created) = store_created else {
        return true_since(conditions, "ContinuousArchiving").is_some();
    };
    true_since(conditions, "ContinuousArchiving").is_some()
        && (true_since(conditions, "Ready").is_some_and(|t| t > created)
            || runs
                .iter()
                .any(|r| r.outcome == Outcome::Succeeded && r.time().is_some_and(|t| t > created)))
}

/// The store as the page shows it.
fn store(read: &StoreRead<'_>, in_use: bool) -> Store {
    let spec = &read.store.spec;
    let configuration = &spec.configuration;
    Store {
        name: read.name().to_owned(),
        destination: filled(Some(&configuration.destination_path)),
        endpoint: filled(configuration.endpoint_url.as_ref()),
        secret_name: configuration
            .s3_credentials
            .as_ref()
            .and_then(|c| c.secret_access_key.as_ref())
            .and_then(|k| filled(Some(&k.name))),
        region: None,
        retention: filled(spec.retention_policy.as_ref()),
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
        secret_name: format!("{name}-app"),
        password_key: "password".to_owned(),
    })
}

/// The application user and database the `initdb` bootstrap made, and the Secret with its
/// credentials.
struct Application {
    database: String,
    username: String,
    own_secret: Option<String>,
}

/// The `initdb` bootstrap of `spec`; the user and the database are `app` unless it says otherwise.
fn application(spec: &ClusterSpec) -> Application {
    let initdb = spec.bootstrap.as_ref().and_then(|b| b.initdb.as_ref());
    let database = initdb
        .and_then(|i| filled(i.database.as_ref()))
        .unwrap_or_else(|| "app".to_owned());
    Application {
        username: initdb
            .and_then(|i| filled(i.owner.as_ref()))
            .unwrap_or_else(|| database.clone()),
        database,
        own_secret: initdb
            .and_then(|i| i.secret.as_ref())
            .and_then(|s| filled(Some(&s.name))),
    }
}

/// The error an `ObjectStore` that does not read leaves: the backups are not known.
fn unreadable_store(name: &str, error: &str) -> ApiStatus {
    ApiStatus::invalid_field(PLUGIN, "ObjectStore", name, "", &error)
}

/// One `Cluster` as a database, with its backups from the namespace's `ObjectStore`s,
/// `ScheduledBackup`s and `Backup`s. Runs are every stored backup and the newest twenty others.
///
/// The store is the `ObjectStore` the `Cluster` names; else the one Zeabur names for it
/// ([`store_name`]), not yet in use, so a half-applied setup shows as such. A store that does not
/// read leaves the backups unknown, and `backups.errors` names it.
///
/// The `Cluster` also stays as read for [`Database::object`], so an edit starts from every field
/// the cluster has. A `Cluster` with no status yet is starting.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
///
/// # Errors
///
/// When the cluster does not read as its kind: a missing `spec` or a field of another shape than
/// the CRD gives. Its own backups that do not read stay in `backups` as rows marked unreadable.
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
    stores: &[DynamicObject],
    scheduled: &[DynamicObject],
    backups: &[DynamicObject],
) -> Result<Database, crate::NotReadable> {
    let cluster = try_parsed::<Cluster>(object)?;
    let spec = &cluster.spec;
    let status = cluster.status.unwrap_or_default();
    let conditions = status.conditions.as_slice();
    let name = object.metadata.name.clone().unwrap_or_default();
    let barman = barman(spec);
    let wanted_store = barman.as_ref().and_then(|b| b.store.clone());
    let in_use = wanted_store.is_some();
    // Only the store this cluster uses, or the one Zeabur names for it, so another cluster's
    // store that does not read does not hide this one.
    let store_shown = wanted_store.unwrap_or_else(|| store_name(&name));
    let mut backup_errors = Vec::new();
    let store_object = stores
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(store_shown.as_str()));
    let read_store = store_object.and_then(|object| match try_parsed::<ObjectStore>(object) {
        Ok(store) => Some(StoreRead { object, store }),
        Err(error) => {
            backup_errors.push(unreadable_store(&store_shown, &error.error));
            None
        }
    });
    let store = read_store.as_ref().map_or_else(
        || {
            (in_use || store_object.is_some()).then(|| Store {
                name: store_shown.clone(),
                destination: None,
                endpoint: None,
                secret_name: None,
                region: None,
                retention: None,
                in_use,
            })
        },
        |read| Some(store(read, in_use)),
    );
    let in_use_store = read_store.as_ref().filter(|_| in_use);
    let members = spec.instances;
    let ready = status.ready_instances.unwrap_or(0);
    let phase = filled(status.phase.as_ref());
    let primary = filled(status.current_primary.as_ref());
    // Recovery runs before the first primary can become ready.
    let recovery = spec
        .bootstrap
        .as_ref()
        .and_then(|b| b.recovery.as_ref())
        .and_then(|r| r.source.as_ref());
    let copy = if primary.is_some()
        && recovery.is_some_and(|source| {
            object
                .metadata
                .annotations
                .as_ref()
                .and_then(|a| a.get(databases::RESTORED_FROM))
                == Some(source)
        }) {
        Outcome::Succeeded
    } else {
        Outcome::Unknown
    };
    let image = filled(status.image.as_ref()).or_else(|| filled(spec.image_name.as_ref()));
    let version = image
        .as_deref()
        .and_then(databases::tag)
        .and_then(|t| t.split('-').next())
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_owned)
        .or_else(|| {
            image
                .is_none()
                .then(|| spec.image_catalog_ref.as_ref().map(|r| r.major.to_string()))
                .flatten()
        });
    let application = application(spec);
    let own_secret = application.own_secret.clone();
    let app = app_user(
        &name,
        own_secret.as_deref(),
        &application.username,
        &application.database,
    );
    let service = filled(status.write_service.as_ref()).unwrap_or_else(|| format!("{name}-rw"));
    let mut found = all_findings(namespace, scheduled, backups, Some(&name));
    let kept_at = store.as_ref().and_then(Store::location);
    // A backup that began after the store was last written went where the store still points.
    let store_written = read_store
        .as_ref()
        .and_then(|s| databases::last_write(&s.object.metadata));
    let since_written = |time: Option<Timestamp>| {
        time.zip(store_written)
            .is_some_and(|(time, written)| time > written)
    };
    let keep_here = |run: &mut Run| {
        if run.outcome == Outcome::Succeeded && run.location.is_none() {
            run.location.clone_from(&kept_at);
        }
    };
    for run in &mut found.runs {
        if since_written(run.started_at) {
            keep_here(run);
        }
    }
    let server = barman
        .as_ref()
        .and_then(|b| b.server.clone())
        .unwrap_or_else(|| name.clone());
    let has_backup = found.runs.iter().any(Run::stored)
        || in_use_store.is_some_and(|s| store_holds_backup(&server, s));
    // The window stays that of the location before until the first backup in the new one. The
    // plugin can fail to write it and still report that backup as completed.
    let newest_run = found
        .runs
        .iter()
        .filter(|r| r.outcome == Outcome::Succeeded)
        .max_by_key(|r| r.time());
    let window_store = in_use_store.filter(|s| {
        let last = || {
            let window = s.window(&server)?;
            window.last_successful_backup_time.as_ref().map(|t| t.0)
        };
        newest_run.map_or_else(
            || since_written(last()),
            |run| {
                run.location.is_some()
                    && run.location == kept_at
                    && last() >= run.started_at.or(run.finished_at)
            },
        )
    });
    // An older backup that is still an object is there too, from the oldest one there on.
    let oldest = window_store
        .and_then(|s| s.window(&server)?.first_recoverability_point.as_ref())
        .map(|t| t.0);
    for run in &mut found.runs {
        if run
            .finished_at
            .zip(oldest)
            .is_some_and(|(finished, oldest)| finished >= oldest)
        {
            keep_here(run);
        }
        run.check_kept_at(kept_at.as_ref());
    }
    let recovery_window = recovery_window(
        &Archive {
            name: &name,
            server: &server,
            spec,
            status: &status,
            store: window_store,
            runs: &found.runs,
        },
        scheduled
            .iter()
            .filter(|o| cluster_of(o) == Some(&name))
            .filter_map(changed)
            .chain(read_store.as_ref().and_then(|s| changed(s.object))),
        &mut backup_errors,
    );
    stored_and_newest(&mut found.runs, 20);
    let storage = spec.storage.as_ref();
    let state = state(
        &object.metadata,
        conditions,
        phase.as_deref(),
        members,
        ready,
    );
    let store_created = in_use_store
        .and_then(|s| s.object.metadata.creation_timestamp.as_ref())
        .map(|t| t.0);
    let archive_failure = archive_failure(conditions, store.as_ref());
    Ok(Database {
        display_name: databases::display_name(&object.metadata),
        provenance: zeabur_graph::provenance(&object.metadata),
        group: None,
        origin: zeabur_model::ObjectReference::complete(
            OPERATOR,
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
        readiness: Some(
            readiness::generic(&object.metadata, &generic_status(conditions)).readiness,
        ),
        conditions: crate::conditions(object)?,
        message: filled(status.phase_reason.as_ref()),
        phase,
        members,
        ready,
        primary,
        version,
        patch_version: None,
        automatic_updates: None,
        image,
        storage: storage.and_then(|s| filled(s.size.as_ref())),
        storage_class: storage.and_then(|s| filled(s.storage_class.as_ref())),
        claims: Vec::new(),
        resources: spec.resources.clone(),
        connection: Connection {
            host: format!("{service}.{namespace}.svc"),
            port: 5432,
            database: Some(application.database),
            username: Some(application.username),
            secret_name: own_secret.unwrap_or_else(|| format!("{name}-app")),
            username_key: Some("username".to_owned()),
            password_key: "password".to_owned(),
            options: None,
        },
        app,
        backups: Backups {
            ready: backup_errors.is_empty()
                && state == State::Ready
                && store.as_ref().is_some_and(|s| s.in_use)
                && backups_ready(conditions, store_created, &found.runs),
            endpoints: store
                .iter()
                .filter(|s| s.destination.is_some())
                .map(|s| s.endpoint.clone())
                .collect(),
            mariadb: BTreeMap::new(),
            store,
            schedules: found.schedules,
            runs: found.runs,
            stored: has_backup,
            current: None,
            standing: Standing::default(),
            recovery_window: recovery_window.filter(|_| backup_errors.is_empty()),
            archive_failure,
            errors: backup_errors,
        },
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

/// What CloudNativePG's objects of one namespace say about its databases, with every run.
///
/// An object that does not read as its kind stays as a row marked unreadable with the reason: it
/// covers no database, and no run of it counts as a backup.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn findings(
    namespace: &str,
    scheduled: &[DynamicObject],
    backups: &[DynamicObject],
) -> Findings {
    all_findings(namespace, scheduled, backups, None)
}

/// The cluster `object` is for, from its raw `spec.cluster.name`.
///
/// Edge: an object that does not read can still say whose it is.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "an object that does not read can still say whose it is"
)]
fn cluster_of(object: &DynamicObject) -> Option<&str> {
    object
        .data
        .pointer("/spec/cluster/name")
        .and_then(serde_json::Value::as_str)
}

/// A `Backup` with no status yet waits to run; a phase CloudNativePG may add later is unknown.
const fn outcome(phase: Option<&BackupPhase>) -> Outcome {
    match phase {
        Some(BackupPhase::Completed) => Outcome::Succeeded,
        Some(BackupPhase::Failed | BackupPhase::WalArchivingFailing | BackupPhase::Invalid) => {
            Outcome::Failed
        }
        None
        | Some(
            BackupPhase::Pending
            | BackupPhase::Started
            | BackupPhase::Running
            | BackupPhase::Finalizing,
        ) => Outcome::Running,
        Some(BackupPhase::Other(_)) => Outcome::Unknown,
    }
}

/// A backup that does not read, for the cluster it names.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`)"
)]
fn unreadable_run(namespace: &str, object: &DynamicObject, error: &crate::NotReadable) -> Run {
    let name = object.metadata.name.clone().unwrap_or_default();
    Run {
        object: Some(BACKUPS.object(namespace, &name)),
        name,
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
        location: None,
        location_unknown: false,
        recorded: None,
        error: Some(error.status()),
    }
}

/// Every schedule and run, of `only` cluster when given; the runs unsorted. An object that does
/// not read stays, marked unreadable, for the cluster it names, or for each when it names none.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
fn all_findings(
    namespace: &str,
    scheduled: &[DynamicObject],
    backups: &[DynamicObject],
    only: Option<&str>,
) -> Findings {
    let mut out = Findings::default();
    let wanted =
        |o: &&DynamicObject| only.is_none() || cluster_of(o).is_none_or(|c| Some(c) == only);
    for object in scheduled.iter().filter(wanted) {
        let object_name = object.metadata.name.as_deref().unwrap_or_default();
        let link = Some(SCHEDULED_BACKUPS.object(namespace, object_name));
        let name = format!("{namespace}/{object_name}");
        let schedule = match try_parsed::<ScheduledBackup>(object) {
            Ok(schedule) => schedule,
            Err(error) => {
                out.schedules.push(Schedule {
                    object: link,
                    name,
                    provider: MODULE.id.to_owned(),
                    targets: cluster_of(object)
                        .and_then(target_named)
                        .into_iter()
                        .collect(),
                    error: Some(error.status()),
                    ..Schedule::default()
                });
                continue;
            }
        };
        let spec = schedule.spec;
        let Some(target) = target_named(&spec.cluster.name) else {
            continue;
        };
        if spec.schedule.is_empty() {
            continue;
        }
        out.schedules.push(Schedule {
            object: link,
            name,
            provider: MODULE.id.to_owned(),
            cron: spec.schedule,
            created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
            paused: spec.suspend.unwrap_or(false),
            targets: vec![target],
            note: None,
            ..Schedule::default()
        });
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for object in backups.iter().filter(wanted) {
        let object_name = object.metadata.name.clone().unwrap_or_default();
        let link = Some(BACKUPS.object(namespace, &object_name));
        let backup = match try_parsed::<Backup>(object) {
            Ok(backup) => backup,
            Err(error) => {
                out.runs.push(unreadable_run(namespace, object, &error));
                continue;
            }
        };
        let Some(target) = target_named(&backup.spec.cluster.name) else {
            continue;
        };
        let status = backup.status.unwrap_or_default();
        let outcome = outcome(status.phase.as_ref());
        let location = backup
            .spec
            .plugin_configuration
            .as_ref()
            .and_then(writes::recorded_location);
        let run = Run {
            name: object_name,
            provider: MODULE.id.to_owned(),
            targets: vec![target],
            outcome,
            started_at: crate::backups::started_at(
                status.started_at.map(|t| t.0),
                &object.metadata,
            ),
            finished_at: status.stopped_at.map(|t| t.0),
            message: filled(status.error.as_ref()),
            restore_from: (outcome == Outcome::Succeeded)
                .then(|| filled(status.backup_id.as_ref()))
                .flatten(),
            location_unknown: false,
            recorded: None,
            location,
            object: link,
            error: None,
        };
        let parent = zeabur_graph::OwnerGraph::references(&object.metadata)
            .iter()
            .find(|owner| owner.api_version == OPERATOR && owner.kind == SCHEDULED_BACKUPS.kind)
            .map(|owner| &owner.name)
            .or_else(|| {
                object
                    .metadata
                    .labels
                    .as_ref()?
                    .get("cnpg.io/scheduled-backup")
            });
        databases::record_run(&mut out.schedules, parent.map(String::as_str), &run);
        out.runs.push(run);
    }
    out
}

/// The kind of a cluster-wide image catalog in a `Cluster`'s `spec.imageCatalogRef`.
const CLUSTER_IMAGE_CATALOG: &str = "ClusterImageCatalog";

/// A `Cluster` that CloudNativePG restarts on a new image, one instance at a time.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rollout {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// How many instances it runs; one stops while it restarts.
    pub members: i64,
}

/// The `Cluster`s that restart when the `ClusterImageCatalog` `catalog` goes from `now` to `next`.
///
/// These are the `Cluster`s among `clusters` that follow a major version whose image changes,
/// sorted by namespace and name. CloudNativePG rolls a changed image out to each `Cluster` that
/// names the catalog and that major [cnpg-image-catalog].
///
/// [cnpg-image-catalog]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/docs/src/image_catalog.md
#[must_use]
pub fn rollouts(
    catalog: &str,
    now: &ClusterImageCatalogSpec,
    next: &ClusterImageCatalogSpec,
    clusters: &[Cluster],
) -> Vec<Rollout> {
    let image = |spec: &ClusterImageCatalogSpec, major: i64| {
        spec.images
            .iter()
            .find(|i| i.major == major)
            .map(|i| i.image.clone())
    };
    let mut out: Vec<Rollout> = clusters
        .iter()
        .filter_map(|cluster| {
            let followed = cluster.spec.image_catalog_ref.as_ref()?;
            let changes = followed.kind == CLUSTER_IMAGE_CATALOG
                && followed.name == catalog
                && image(now, followed.major) != image(next, followed.major);
            changes.then(|| Rollout {
                namespace: cluster.metadata.namespace.clone().unwrap_or_default(),
                name: cluster.metadata.name.clone().unwrap_or_default(),
                members: cluster.spec.instances,
            })
        })
        .collect();
    out.sort();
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
        use zeabur_model::ObjectReference;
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
            Some(ObjectReference::complete(
                "postgresql.cnpg.io/v1",
                "ScheduledBackup",
                Some("shop"),
                "nightly"
            ))
        );
        assert_eq!(
            found.runs[0].object,
            Some(ObjectReference::complete(
                "postgresql.cnpg.io/v1",
                "Backup",
                Some("shop"),
                "nightly-1"
            ))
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

    fn following(namespace: &str, name: &str, catalog_ref: &serde_json::Value) -> DynamicObject {
        object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": name, "namespace": namespace},
            "spec": {"instances": 1, "imageCatalogRef": catalog_ref},
        }))
    }

    fn images(images: &[(i64, &str)]) -> ClusterImageCatalogSpec {
        ClusterImageCatalogSpec {
            images: images
                .iter()
                .map(|(major, image)| crd::CatalogImage {
                    major: *major,
                    image: (*image).to_owned(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_new_image_of_a_major_restarts_the_clusters_that_follow_it_and_no_others() {
        let catalog_ref = |kind: &str, name: &str, major: i64| serde_json::json!({"apiGroup": "postgresql.cnpg.io", "kind": kind, "name": name, "major": major});
        let mut three = following("b", "pg", &catalog_ref("ClusterImageCatalog", "std", 18));
        three.data["spec"]["instances"] = serde_json::json!(3);
        let clusters = [
            three,
            following("a", "pg", &catalog_ref("ClusterImageCatalog", "std", 18)),
            following("a", "old", &catalog_ref("ClusterImageCatalog", "std", 17)),
            following(
                "a",
                "other",
                &catalog_ref("ClusterImageCatalog", "minimal", 18),
            ),
            following("a", "own", &catalog_ref("ImageCatalog", "std", 18)),
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pinned", "namespace": "a"},
                "spec": {"instances": 1, "imageName": "ghcr.io/cloudnative-pg/postgresql:18"},
            })),
        ];
        let clusters = crate::try_parsed_all(&clusters).unwrap();
        let now = images(&[(17, "pg:17.1"), (18, "pg:18.1")]);
        let next = images(&[(17, "pg:17.1"), (18, "pg:18.2")]);
        let restarted = rollouts("std", &now, &next, &clusters);
        assert_eq!(
            restarted
                .iter()
                .map(|r| (r.namespace.as_str(), r.name.as_str(), r.members))
                .collect::<Vec<_>>(),
            [("a", "pg", 1), ("b", "pg", 3)]
        );
        assert_eq!(rollouts("std", &now, &now, &clusters), []);
    }

    #[test]
    fn a_cluster_on_an_image_catalog_shows_its_major_until_the_operator_reports_the_image() {
        let pg = following(
            "shop",
            "pg",
            &serde_json::json!({"apiGroup": "postgresql.cnpg.io", "kind": "ClusterImageCatalog",
                                "name": "std", "major": 17}),
        );
        let db = database("shop", &pg, &[], &[], &[]);
        assert_eq!(db.version.as_deref(), Some("17"));
        assert_eq!(db.image, None);
    }

    #[test]
    fn a_weekly_backup_cannot_hide_a_stopped_daily_schedule() {
        use crate::database_standing::{BackupState, standing};

        let pg = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg"}, "spec": {"instances": 1, "plugins": [{
                "name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                "parameters": {"barmanObjectName": "store"}}]}
        }));
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "store"}, "spec": {"configuration": {"destinationPath": "s3://b/p"}}
        }));
        let schedule = |name: &str, cron: &str, made: &str| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                "metadata": {"name": name, "creationTimestamp": made},
                "spec": {"schedule": cron, "cluster": {"name": "pg"}}
            }))
        };
        let run = |name: &str, at: &str| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                "metadata": {"name": name, "labels": {"cnpg.io/scheduled-backup": name}},
                "spec": {"cluster": {"name": "pg"}},
                "status": {"phase": "completed", "startedAt": at}
            }))
        };
        let old = "2026-10-01T00:00:00Z";
        let daily = run("daily", "2026-10-23T03:00:00Z");
        let weekly = run("weekly", "2026-10-25T03:00:00Z");
        let check = |made: &str, runs: &[DynamicObject]| {
            let schedules = [
                schedule("daily", "0 0 3 * * *", made),
                schedule("weekly", "0 0 3 * * 0", old),
            ];
            let db = database("shop", &pg, std::slice::from_ref(&store), &schedules, runs);
            standing(&db, None, "2026-10-26T09:00:00Z".parse().unwrap())
        };
        let stopped = check(old, &[daily.clone(), weekly.clone()]);
        assert_eq!(stopped.state, BackupState::Failing);
        assert_eq!(stopped.missed_schedule.as_deref(), Some("daily"));
        assert_eq!(
            stopped.failing_since,
            Some("2026-10-24T03:00:00Z".parse().unwrap())
        );
        assert_eq!(
            check(old, std::slice::from_ref(&weekly)).state,
            BackupState::Unknown
        );
        assert_eq!(
            check("2026-10-26T08:00:00Z", &[daily.clone(), weekly.clone()]).state,
            BackupState::Ok
        );
        let mut unnamed = weekly;
        unnamed.metadata.labels = None;
        let manual = check(old, &[daily, unnamed]);
        assert_eq!(manual.missed_schedule.as_deref(), Some("daily"));
        assert_eq!(manual.failing_since, stopped.failing_since);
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
        assert_eq!(db.connection.secret_name, "pg-app");
        assert_eq!(db.connection.username.as_deref(), Some("app"));
        assert_eq!(
            db.app
                .as_ref()
                .map(|a| (a.secret_name.as_str(), a.database.as_deref())),
            Some(("pg-app", Some("app")))
        );
        let store = db.backups.store.unwrap();
        assert!(store.in_use);
        assert_eq!(store.retention.as_deref(), Some("30d"));
        assert_eq!(store.secret_name.as_deref(), Some("pg-backups-s3"));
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
            "status": {"phase": "completed", "startedAt": "2026-10-22T16:50:00Z",
                       "stoppedAt": "2026-10-22T17:00:00Z"}
        }));
        assert!(
            database("shop", &before, &[store], &[], &[done])
                .backups
                .ready
        );
    }

    #[test]
    fn the_recovery_window_starts_at_the_stores_first_point_and_ends_when_archiving_fails() {
        let cluster = |parameters: serde_json::Value, archiving: &str| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1, "postgresql": {"parameters": parameters},
                         "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": "pg-backups",
                                                     "serverName": "pg-v2"}}]},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                           "currentPrimaryTimestamp": "2026-10-19T08:00:00.000000Z",
                           "conditions": [{"type": "ContinuousArchiving", "status": archiving, "message": "",
                                           "reason": "Reason", "lastTransitionTime": "2026-10-22T16:02:32Z"}]}
            }))
        };
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop",
                         "managedFields": [{"manager": "zeabur", "operation": "Apply",
                                            "time": "2026-10-19T09:00:00Z"}]},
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
                .map(|w| (w.earliest_at.unwrap(), w.lag_seconds, w.stopped_at))
        };
        let first: Timestamp = "2026-10-20T03:05:00Z".parse().unwrap();
        let cases = [
            (
                "default archive_timeout",
                serde_json::json!({}),
                "True",
                Some((first, 300, None)),
            ),
            (
                "its own archive_timeout",
                serde_json::json!({"archive_timeout": "1h"}),
                "True",
                Some((first, 3600, None)),
            ),
            (
                "archive_timeout in seconds",
                serde_json::json!({"archive_timeout": "90"}),
                "True",
                Some((first, 90, None)),
            ),
            (
                "no archive_timeout",
                serde_json::json!({"archive_timeout": "0"}),
                "True",
                None,
            ),
            (
                "archiving fails",
                serde_json::json!({}),
                "False",
                Some((first, 300, Some("2026-10-22T16:02:32Z".parse().unwrap()))),
            ),
            (
                "archiving not known",
                serde_json::json!({}),
                "Unknown",
                None,
            ),
        ];
        for (case, parameters, archiving, want) in cases {
            assert_eq!(window(&cluster(parameters, archiving)), want, "{case}");
        }
    }

    /// The store's first point is 20 October; the archive may have a gap at any event after it.
    #[test]
    fn the_log_is_complete_from_the_first_backup_after_what_can_leave_a_gap() {
        const MADE: &str = "2026-10-19T09:00:00Z";
        let found = |promoted: &str, scheduled: &str, nights: &[&str]| {
            let pg = object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 2,
                         "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": "pg-backups"}}]},
                "status": {"currentPrimaryTimestamp": promoted,
                           "conditions": [{"type": "ContinuousArchiving", "status": "True",
                                           "lastTransitionTime": "2026-10-24T16:02:32Z"}]}
            }));
            let store = object(serde_json::json!({
                "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                "metadata": {"name": "pg-backups", "namespace": "shop",
                             "managedFields": [{"manager": "zeabur", "operation": "Apply", "time": MADE}]},
                "spec": {"configuration": {"destinationPath": "s3://b/p"}},
                "status": {"serverRecoveryWindow": {
                    "pg": {"firstRecoverabilityPoint": "2026-10-20T03:05:00Z",
                           "lastSuccessfulBackupTime": "2026-10-23T03:05:00Z"}}}
            }));
            let schedule = object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                "metadata": {"name": "pg-scheduled", "namespace": "shop", "creationTimestamp": MADE,
                             "managedFields": [
                                 {"manager": "zeabur", "operation": "Update", "time": scheduled},
                                 {"manager": "manager", "operation": "Update", "subresource": "status",
                                  "time": "2026-10-25T03:00:00Z"}]},
                "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "pg"}}
            }));
            let backups: Vec<DynamicObject> = nights
                .iter()
                .map(|night| {
                    object(serde_json::json!({
                        "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                        "metadata": {"name": format!("pg-{night}"), "namespace": "shop"},
                        "spec": {"cluster": {"name": "pg"}, "method": "plugin"},
                        "status": {"phase": "completed", "backupId": night,
                                   "startedAt": format!("{night}T03:00:00Z"),
                                   "stoppedAt": format!("{night}T03:05:00Z")}
                    }))
                })
                .collect();
            let window = database("shop", &pg, &[store], &[schedule], &backups)
                .backups
                .recovery_window
                .unwrap();
            window.archive_break.map(|b| {
                let complete_from = b.complete_from.map(|t| t.to_string());
                (b.reason, b.at.to_string(), complete_from)
            })
        };
        let nights = ["2026-10-20", "2026-10-22", "2026-10-23"];
        let from = |at: &str| Some(at.to_owned());
        let cases = [
            (
                "nothing since the first backup",
                (MADE, MADE, &nights[..]),
                None,
            ),
            (
                "another primary",
                ("2026-10-21T10:00:00.123456Z", MADE, &nights[..]),
                Some((
                    ArchiveBreakReason::PrimaryChanged,
                    "2026-10-21T10:00:00.123456Z".to_owned(),
                    from("2026-10-22T03:05:00Z"),
                )),
            ),
            (
                "backups on again, after another primary",
                ("2026-10-21T10:00:00Z", "2026-10-22T12:00:00Z", &nights[..]),
                Some((
                    ArchiveBreakReason::PrimaryChanged,
                    "2026-10-21T10:00:00Z".to_owned(),
                    from("2026-10-23T03:05:00Z"),
                )),
            ),
            (
                "another primary during the newest backup",
                ("2026-10-23T03:01:00Z", MADE, &nights[..]),
                Some((
                    ArchiveBreakReason::PrimaryChanged,
                    "2026-10-23T03:01:00Z".to_owned(),
                    None,
                )),
            ),
        ];
        for (case, (promoted, scheduled, nights), want) in cases {
            assert_eq!(found(promoted, scheduled, nights), want, "{case}");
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
        let state = |status: serde_json::Value| {
            let cluster = object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 3},
                "status": status
            }));
            database("shop", &cluster, &[], &[], &[]).state
        };
        let condition = |kind: &str, status: &str| {
            serde_json::json!({"type": kind, "status": status, "reason": "Reason",
                "message": "", "lastTransitionTime": "2026-10-22T16:02:02Z"})
        };
        let ready = |status: &str| condition("Ready", status);
        assert_eq!(
            state(serde_json::json!({
                "phase": "Cluster in healthy state", "readyInstances": 2,
                "conditions": [ready("True")]
            })),
            State::Degraded
        );
        assert_eq!(
            state(serde_json::json!({
                "phase": "Cluster is unrecoverable and needs manual intervention",
                "conditions": [ready("False")]
            })),
            State::Failed
        );
        assert_eq!(
            state(serde_json::json!({
                "phase": "Cluster is unrecoverable and needs manual intervention",
                "conditions": [ready("False"), condition("cnpg.io/hibernation", "True")]
            })),
            State::Paused
        );
        assert_eq!(
            state(serde_json::json!({"phase": "Setting up primary"})),
            State::Progressing
        );
        assert_eq!(state(serde_json::json!({})), State::Progressing);
    }

    #[test]
    fn a_ready_cluster_needs_a_recovery_bootstrap_to_confirm_a_restore() {
        let stage = |bootstrap: serde_json::Value| {
            let copy = object(serde_json::json!({
                "apiVersion":"postgresql.cnpg.io/v1","kind":"Cluster",
                "metadata":{"name":"copy","annotations":{"zeabur.com/restored-from":"pg"}},
                "spec":{"instances":1,"bootstrap":bootstrap},
                "status":{"readyInstances":1,"currentPrimary":"copy-1",
                    "conditions":[{"type":"Ready","status":"True","reason":"Ready",
                        "message":"","lastTransitionTime":"2026-10-22T16:02:41Z"}]}
            }));
            database("shop", &copy, &[], &[], &[])
                .restored
                .unwrap()
                .stage
        };
        assert_eq!(
            stage(serde_json::json!({"initdb":{}})),
            databases::RestoreStage::Unknown
        );
        assert_eq!(
            stage(serde_json::json!({"recovery":{"source":"pg"}})),
            databases::RestoreStage::Restored
        );
    }

    #[test]
    fn a_copy_whose_recovery_failed_says_so_with_the_operators_reason() {
        let copy = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "copy", "namespace": "shop",
                         "annotations": {"zeabur.com/restored-from": "pg"}},
            "spec": {"instances": 1},
            "status": {"phase": UNRECOVERABLE, "phaseReason": "One or more instance Jobs failed",
                "conditions": [{"type": "Ready", "status": "False", "reason": "ClusterIsNotReady",
                    "message": "", "lastTransitionTime": "2026-12-26T18:00:00Z"}]}
        }));
        let copy = database("shop", &copy, &[], &[], &[]);
        assert_eq!(
            copy.restored.unwrap().stage,
            databases::RestoreStage::Failed
        );
        assert_eq!(
            copy.message.as_deref(),
            Some("One or more instance Jobs failed")
        );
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
        assert_eq!(db.state, State::Progressing);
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
    fn a_backup_older_than_many_failures_is_listed_and_one_only_in_the_store_is_stored() {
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
                           "startedAt": format!("2026-10-{:02}T02:00:00Z", n),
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
        let (kept, failed): (Vec<_>, Vec<_>) = db.backups.runs.iter().partition(|r| r.stored());
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].name, "pg-1");
        assert_eq!(failed.len(), 20);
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
            "spec": {"cluster": {"name": "db"}}, "status": 7
        }));
        let good = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "fine", "namespace": "shop"},
            "spec": {"cluster": {"name": "db"}},
            "status": {"phase": "completed", "backupId": "20261201T000000"}
        }));
        let found = findings("shop", &[], &[broken, good]);
        let odd = found.runs.iter().find(|r| r.name == "odd").unwrap();
        assert!(odd.error.is_some());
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
            "spec": {"cluster": {"name": "db"}}, "status": 7
        }));
        let found = findings("shop", &[broken], &[broken_run]);
        let targets = [target_named("db").unwrap(), target_named("other").unwrap()];
        let covered = crate::backups::coverage(Timestamp::UNIX_EPOCH, &targets, &[found]);
        assert_eq!(covered[0].scheduled_by, Vec::<String>::new());
        let points: Vec<_> = covered[0].points.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(points, ["odd"]);
        assert_eq!(covered[0].state, crate::backups::CoverageState::Unknown);
        assert_eq!(
            unread(&covered[0].errors),
            [("ScheduledBackup", "nightly"), ("Backup", "odd")]
        );
        let gaps = crate::backups::unscheduled(&covered);
        assert_eq!(
            gaps.iter()
                .map(|c| c.target.name.as_str())
                .collect::<Vec<_>>(),
            ["other"]
        );
    }

    /// The kind and name of each object that does not read, checking each is `422 Invalid` with a
    /// cause at the root field.
    fn unread(errors: &[ApiStatus]) -> Vec<(&str, &str)> {
        errors
            .iter()
            .map(|e| {
                assert_eq!((e.code, e.reason.as_str()), (422, "Invalid"));
                assert!(e.names_whole_object(), "{e:?}");
                let details = e.details.as_ref().unwrap();
                (details.kind.as_str(), details.name.as_str())
            })
            .collect()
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
        assert!(found.runs[0].error.is_some());
        let covered = crate::backups::coverage(
            Timestamp::UNIX_EPOCH,
            &[target_named("db").unwrap()],
            &[findings("shop", &[], &[nameless])],
        );
        assert_eq!(unread(&covered[0].errors), [("Backup", "lost")]);
        assert_eq!(crate::backups::unscheduled(&covered).len(), 0);
        let claim = Target {
            kind: TargetKind::Volume,
            name: "data".to_owned(),
            engine: None,
        };
        let volume = crate::backups::coverage(
            Timestamp::UNIX_EPOCH,
            &[claim],
            &[findings("shop", &[], &[nameless_again()])],
        );
        assert_eq!(volume[0].errors, []);
        assert_eq!(crate::backups::unscheduled(&volume).len(), 1);
    }

    #[test]
    fn a_cluster_that_is_not_the_shape_of_its_kind_is_not_readable() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop"}, "spec": "oops"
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

    fn upstream(yaml: &str) -> DynamicObject {
        serde_saphyr::from_str(yaml).unwrap()
    }

    #[test]
    fn the_examples_of_the_pinned_release_read() {
        let cluster = upstream(include_str!(
            "../fixtures/upstream/cloudnative-pg-v1.30.1/cluster-example-full.yaml"
        ));
        let schedule = upstream(include_str!(
            "../fixtures/upstream/cloudnative-pg-v1.30.1/scheduled-backup-example.yaml"
        ));
        let backup = upstream(include_str!(
            "../fixtures/upstream/cloudnative-pg-v1.30.1/backup-example.yaml"
        ));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert_eq!(db.members, 3);
        assert_eq!(db.version.as_deref(), Some("18.6"));
        assert_eq!(db.storage.as_deref(), Some("1Gi"));
        assert_eq!(db.storage_class.as_deref(), Some("standard"));
        assert_eq!(db.connection.secret_name, "cluster-example-app-user");
        assert!(db.resources.is_some());
        assert_eq!(db.backups.errors, []);
        let found = findings("shop", &[schedule], &[backup]);
        assert_eq!(found.schedules[0].cron, "0 0 0 * * *");
        assert_eq!(found.schedules[0].error, None);
        assert_eq!(
            found.runs[0].targets,
            vec![target_named("pg-backup").unwrap()]
        );
        assert_eq!(found.runs[0].error, None);
    }

    #[test]
    fn extra_fields_and_a_new_enum_value_still_read() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 2, "somethingNew": {"a": [1, 2]},
                     "storage": {"size": "5Gi", "newKnob": true}},
            "status": {"phase": "A phase a later release adds", "readyInstances": 2,
                       "conditions": [
                           {"type": "Ready", "status": "True", "observedGeneration": 4,
                            "lastTransitionTime": "2026-10-22T16:02:41Z"},
                           {"type": "ADifferentCondition", "status": "Unknown",
                            "lastTransitionTime": "2026-10-22T16:02:41Z"}]}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "pg"}, "method": "aNewMethod", "extra": 1},
            "status": {"phase": "aNewPhase", "extra": {"x": 1}}
        }));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.storage.as_deref(), Some("5Gi"));
        assert_eq!(db.message, None);
        let found = findings("shop", &[], &[backup]);
        assert_eq!(found.runs[0].error, None);
        assert_eq!(found.runs[0].outcome, Outcome::Unknown);
    }

    #[test]
    fn a_cluster_or_backup_without_status_is_pending_and_a_status_that_does_not_read_is_a_gap() {
        let cluster = |status: Option<serde_json::Value>| {
            let mut cluster = serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1}
            });
            if let Some(status) = status {
                cluster["status"] = status;
            }
            object(cluster)
        };
        let db = database("shop", &cluster(None), &[], &[], &[]);
        assert_eq!((db.state, db.phase), (State::Progressing, None));
        for status in [
            serde_json::json!({"readyInstances": "one"}),
            serde_json::json!({"conditions": [{"type": "Ready", "status": "Maybe",
                "lastTransitionTime": "2026-10-22T16:02:41Z"}]}),
        ] {
            let error = super::database("shop", &cluster(Some(status)), &[], &[], &[]).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("Cluster", "pg")
            );
        }

        let backup = |status: Option<serde_json::Value>| {
            let mut backup = serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                "metadata": {"name": "pg-1", "namespace": "shop"},
                "spec": {"cluster": {"name": "pg"}}
            });
            if let Some(status) = status {
                backup["status"] = status;
            }
            object(backup)
        };
        for waiting in [None, Some(serde_json::json!({}))] {
            let found = findings("shop", &[], &[backup(waiting)]);
            assert_eq!(
                (found.runs[0].outcome, found.runs[0].error.as_ref()),
                (Outcome::Running, None)
            );
        }
        for status in [
            serde_json::json!({"phase": 7}),
            serde_json::json!({"phase": "completed", "startedAt": 5}),
        ] {
            let found = findings("shop", &[], &[backup(Some(status))]);
            assert_eq!(found.runs[0].outcome, Outcome::Unknown);
            assert!(found.runs[0].error.is_some());
            assert!(!found.runs[0].stored());
        }
    }

    #[test]
    fn an_object_that_does_not_read_is_one_gap_and_the_others_still_read() {
        for spec in [
            serde_json::json!({"instances": "three"}),
            serde_json::json!({"instances": 1, "plugins": [{"isWALArchiver": true}]}),
            serde_json::json!({"instances": 1, "bootstrap": {"initdb": {"owner": 5}}}),
            serde_json::Value::Null,
        ] {
            let cluster = object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"}, "spec": spec
            }));
            assert!(super::database("shop", &cluster, &[], &[], &[]).is_err());
        }
        let schedule = |name: &str, suspend: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                "metadata": {"name": name, "namespace": "shop"},
                "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "pg"}, "suspend": suspend}
            }))
        };
        let found = findings(
            "shop",
            &[
                schedule("broken", serde_json::json!("yes")),
                schedule("nightly", serde_json::json!(false)),
            ],
            &[],
        );
        let rows: Vec<_> = found
            .schedules
            .iter()
            .map(|s| (s.name.as_str(), s.error.is_some(), s.targets.len()))
            .collect();
        assert_eq!(rows, [("shop/broken", true, 1), ("shop/nightly", false, 1)]);
    }

    #[test]
    fn a_schedule_or_run_without_a_spec_is_unreadable_not_dropped() {
        let schedule = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
            "metadata": {"name": "nightly", "namespace": "shop"}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-1", "namespace": "shop"}, "spec": null
        }));
        let found = findings("shop", &[schedule], &[backup]);
        assert_eq!(found.schedules.len(), 1);
        assert!(found.schedules[0].error.is_some());
        assert_eq!(found.runs.len(), 1);
        assert!(found.runs[0].error.is_some());
    }

    #[test]
    fn a_store_that_does_not_read_leaves_the_backups_unknown() {
        let pg = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1, "storage": {"size": "1Gi"},
                     "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                  "parameters": {"barmanObjectName": "pg-backups"}}]},
            "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                       "conditions": [
                {"type": "ContinuousArchiving", "status": "True", "lastTransitionTime": "2026-10-22T16:02:32Z"},
                {"type": "Ready", "status": "True", "lastTransitionTime": "2026-10-22T16:02:41Z"}]}
        }));
        let store = |spec: serde_json::Value, status: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                "metadata": {"name": "pg-backups", "namespace": "shop"},
                "spec": spec, "status": status
            }))
        };
        let readable = serde_json::json!({"configuration": {"destinationPath": "s3://b/p"}});
        for (spec, status) in [
            (serde_json::Value::Null, serde_json::json!({})),
            (serde_json::json!({}), serde_json::json!({})),
            (
                serde_json::json!({"configuration": {}}),
                serde_json::json!({}),
            ),
            (
                serde_json::json!({"configuration": {"destinationPath": "s3://b/p",
                    "s3Credentials": {"secretAccessKey": {"key": "K"}}}}),
                serde_json::json!({}),
            ),
            (
                readable.clone(),
                serde_json::json!({"serverRecoveryWindow": {"pg": {"lastSuccessfulBackupTime": 5}}}),
            ),
        ] {
            let case = format!("{spec} {status}");
            let db = database("shop", &pg, &[store(spec, status)], &[], &[]);
            assert_eq!(db.state, State::Ready, "{case}");
            assert!(!db.backups.ready, "{case}");
            assert!(!db.backups.stored, "{case}");
            assert_eq!(db.backups.recovery_window, None, "{case}");
            assert_eq!(
                db.backups
                    .errors
                    .iter()
                    .filter_map(|e| e.details.as_ref())
                    .map(|d| (d.kind.as_str(), d.name.as_str()))
                    .collect::<Vec<_>>(),
                [("ObjectStore", "pg-backups")],
                "{case}"
            );
            let shown = db.backups.store.unwrap();
            assert_eq!((shown.name.as_str(), shown.in_use), ("pg-backups", true));
        }
        let db = database(
            "shop",
            &pg,
            &[store(readable, serde_json::json!({}))],
            &[],
            &[],
        );
        assert!(db.backups.ready);
        assert_eq!(db.backups.errors, []);
    }

    #[test]
    fn readiness_follows_the_conditions_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(
                serde_json::json!({"phase": "Cluster in healthy state"}),
                conditions.as_ref(),
            );
            let cluster = object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1},
                "status": status
            }));
            let db = database("shop", &cluster, &[], &[], &[]);
            assert_eq!(db.readiness.map(|r| (r.status, r.reason)), Some(readiness));
            assert_eq!(db.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }
}
