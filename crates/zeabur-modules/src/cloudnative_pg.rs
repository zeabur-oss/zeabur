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

mod view;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use zeabur_kube::DynamicObject;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};
use zeabur_model::{Field, ViewGap};

use self::view::{OPERATOR, PLUGIN};
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::databases::{
    self, AppUser, ArchiveFailure, Backups, Connection, Database, Engine, RecoveryWindow, State,
    Store,
};
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled};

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

/// What a `Cluster`, or an object of its backups, says that Zeabur could not read, by what it
/// would have decided. Each entry names the field and the operator version.
#[derive(Default)]
struct Gaps {
    /// The instance count and the conditions: without them the state is not known.
    state: Vec<ViewGap>,
    /// The application user and the Service: without them there is no connection to give.
    connection: Vec<ViewGap>,
    /// Shown values: the phase, the image, the storage and the resources.
    shown: Vec<ViewGap>,
    /// Whether a backup can start, what is stored and the times to recover to.
    backups: Vec<ViewGap>,
}

/// `gaps` worded, without repeats.
fn join(gaps: &[ViewGap]) -> String {
    unique(gaps)
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// A condition of a `Cluster` that read.
struct Cond {
    kind: String,
    status: String,
    reason: Option<String>,
    message: Option<String>,
    since: Option<Timestamp>,
}

/// The conditions of a `Cluster`. One whose type or status does not read is left out, and
/// without it neither the state nor the backups are known.
fn conditions(status: &view::ClusterStatus, gaps: &mut Gaps) -> Vec<Cond> {
    let mut seen = Vec::new();
    let list = status
        .conditions
        .get("status.conditions", OPERATOR, &mut seen)
        .map_or(&[][..], Vec::as_slice);
    let mut out = Vec::new();
    for c in list {
        let kind = c.kind.need("status.conditions[].type", OPERATOR, &mut seen);
        let state = c
            .status
            .need("status.conditions[].status", OPERATOR, &mut seen);
        let (Some(kind), Some(state)) = (kind, state) else {
            continue;
        };
        let since = c
            .last_transition_time
            .get(
                "status.conditions[].lastTransitionTime",
                OPERATOR,
                &mut seen,
            )
            .and_then(|t| match t.parse() {
                Ok(time) => Some(time),
                Err(e) => {
                    seen.push(ViewGap::unread(
                        "status.conditions[].lastTransitionTime",
                        OPERATOR,
                        &e,
                    ));
                    None
                }
            });
        out.push(Cond {
            kind: kind.clone(),
            status: state.clone(),
            reason: c.reason.value().cloned(),
            message: c.message.value().cloned(),
            since,
        });
    }
    gaps.state.extend(seen.iter().cloned());
    gaps.backups.extend(seen);
    out
}

/// The conditions of a `Cluster`, as the kstatus generic rule reads them.
fn generic_status(conditions: &[Cond]) -> GenericStatus {
    GenericStatus {
        observed_generation: None,
        conditions: conditions
            .iter()
            .map(|c| Condition {
                type_: c.kind.clone(),
                status: c.status.clone(),
                reason: Some(c.reason.clone().unwrap_or_default()),
                message: Some(c.message.clone().unwrap_or_default()),
            })
            .collect(),
    }
}

/// The state of a `Cluster` by the kstatus generic rule and its ready instances. A hibernated
/// `Cluster` is paused. One with no `Ready` condition yet is progressing when it has a phase or
/// no conditions at all.
fn state(
    metadata: &ObjectMeta,
    conditions: &[Cond],
    has_phase: bool,
    members: i64,
    ready: i64,
) -> State {
    let status = generic_status(conditions);
    if status
        .conditions
        .iter()
        .any(|c| c.type_ == HIBERNATION && c.status == "True")
    {
        return State::Paused;
    }
    let readiness = readiness::generic(metadata, &status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => {
            databases::by_members(members, ready)
        }
        Status::Current if has_phase || status.conditions.is_empty() => State::Progressing,
        Status::Current => State::Unknown,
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
fn barman(spec: &view::ClusterSpec, gaps: &mut Vec<ViewGap>) -> Option<Barman> {
    let plugins = spec.plugins.get("spec.plugins", OPERATOR, gaps)?;
    let plugin = plugins.iter().find(|p| {
        p.name
            .need("spec.plugins[].name", OPERATOR, gaps)
            .is_some_and(|n| n == BARMAN_CLOUD_PLUGIN)
            && p.enabled.get("spec.plugins[].enabled", OPERATOR, gaps) != Some(&false)
    })?;
    let parameters = plugin
        .parameters
        .get("spec.plugins[].parameters", OPERATOR, gaps);
    let parameter = |key: &str| parameters.and_then(|p| p.get(key)).cloned();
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
struct StoreRead<'a> {
    object: &'a DynamicObject,
    view: view::ObjectStore,
}

impl StoreRead<'_> {
    fn name(&self) -> &str {
        self.object.metadata.name.as_deref().unwrap_or_default()
    }

    /// The recovery window of `server`, from the plugin's `status.serverRecoveryWindow`.
    fn window(&self, server: &str, gaps: &mut Vec<ViewGap>) -> Option<&view::RecoveryWindow> {
        self.view
            .status
            .as_ref()?
            .server_recovery_window
            .get("status.serverRecoveryWindow", PLUGIN, gaps)?
            .get(server)
    }
}

/// The times a new database can start from: see the module's "Recovery window".
fn recovery_window(
    spec: &view::ClusterSpec,
    conditions: &[Cond],
    server: &str,
    store: Option<&StoreRead<'_>>,
    gaps: &mut Vec<ViewGap>,
) -> Option<RecoveryWindow> {
    true_since(conditions, "ContinuousArchiving")?;
    let first = store?
        .window(server, gaps)?
        .first_recoverability_point
        .get(
            "status.serverRecoveryWindow.<server>.firstRecoverabilityPoint",
            PLUGIN,
            gaps,
        )?;
    let first = match first.parse() {
        Ok(time) => time,
        Err(e) => {
            gaps.push(ViewGap::unread(
                "status.serverRecoveryWindow.<server>.firstRecoverabilityPoint",
                PLUGIN,
                &e,
            ));
            return None;
        }
    };
    let archive_timeout = spec
        .postgresql
        .get("spec.postgresql", OPERATOR, gaps)
        .and_then(|p| {
            p.parameters
                .get("spec.postgresql.parameters", OPERATOR, gaps)
        })
        .and_then(|p| filled(p.get("archive_timeout")));
    let lag_seconds = archive_timeout
        .map_or(Some(300), |setting| {
            let lag = seconds(&setting);
            if lag.is_none() {
                gaps.push(ViewGap::unread(
                    "spec.postgresql.parameters.archive_timeout",
                    OPERATOR,
                    &format!("{setting:?} is not a time"),
                ));
            }
            lag
        })
        .filter(|s| *s > 0)?;
    Some(RecoveryWindow {
        earliest_at: first,
        lag_seconds,
    })
}

/// The store holds a backup of the `Cluster`: its recovery window has a first point or a last
/// successful backup [barman-cloud-api].
fn store_holds_backup(server: &str, store: &StoreRead<'_>, gaps: &mut Vec<ViewGap>) -> bool {
    store.window(server, gaps).is_some_and(|w| {
        let first = w
            .first_recoverability_point
            .get(
                "status.serverRecoveryWindow.<server>.firstRecoverabilityPoint",
                PLUGIN,
                gaps,
            )
            .is_some();
        let last = w
            .last_successful_backup_time
            .get(
                "status.serverRecoveryWindow.<server>.lastSuccessfulBackupTime",
                PLUGIN,
                gaps,
            )
            .is_some();
        first || last
    })
}

/// The condition `kind` of a `Cluster` with `status`.
fn condition_of<'a>(conditions: &'a [Cond], kind: &str, status: &str) -> Option<&'a Cond> {
    conditions
        .iter()
        .find(|c| c.kind == kind && c.status == status)
}

/// When the condition `kind` last turned true, if it is true.
fn true_since(conditions: &[Cond], kind: &str) -> Option<Timestamp> {
    condition_of(conditions, kind, "True")?.since
}

/// Archiving fails: `ContinuousArchiving` is `False`, with the operator's message and the
/// destination the `Cluster` archives to. The message is the archiver's exit status; the S3 error
/// itself is only in the plugin's log, which no Kubernetes object carries.
fn archive_failure(conditions: &[Cond], store: Option<&Store>) -> Option<ArchiveFailure> {
    let failing = condition_of(conditions, "ContinuousArchiving", "False")?;
    Some(ArchiveFailure {
        message: failing.message.clone().filter(|m| !m.is_empty()),
        destination: store.and_then(|s| s.destination.clone()),
        since: failing.since,
    })
}

/// A backup can start: the instances run with the plugin's sidecar. `ContinuousArchiving` is
/// true even without an archiver, so the cluster must also have become ready again after the
/// store was made (the operator restarts the instances to add the sidecar), or have finished a
/// backup since.
fn backups_ready(conditions: &[Cond], store_created: Option<Timestamp>, runs: &[Run]) -> bool {
    let Some(created) = store_created else {
        return true_since(conditions, "ContinuousArchiving").is_some();
    };
    true_since(conditions, "ContinuousArchiving").is_some()
        && (true_since(conditions, "Ready").is_some_and(|t| t > created)
            || runs
                .iter()
                .any(|r| r.outcome == Outcome::Succeeded && r.time().is_some_and(|t| t > created)))
}

/// The store as the page shows it. A field of the `ObjectStore` that does not read leaves its
/// value out, and is a gap of the backups.
fn store(read: &StoreRead<'_>, in_use: bool, gaps: &mut Vec<ViewGap>) -> Store {
    let mut own = Vec::new();
    let spec = read.view.spec.as_ref();
    if spec.is_none() {
        own.push(ViewGap::unset("spec", PLUGIN));
    }
    let configuration =
        spec.and_then(|s| s.configuration.need("spec.configuration", PLUGIN, &mut own));
    let text = |field: Option<&Field<String>>, path: &str, own: &mut Vec<ViewGap>| {
        filled(field.and_then(|f| f.get(path, PLUGIN, own)))
    };
    let destination = configuration
        .and_then(|c| {
            c.destination_path
                .need("spec.configuration.destinationPath", PLUGIN, &mut own)
        })
        .and_then(|d| filled(Some(d)));
    let endpoint = text(
        configuration.map(|c| &c.endpoint_url),
        "spec.configuration.endpointURL",
        &mut own,
    );
    let secret = configuration
        .and_then(|c| {
            c.s3_credentials
                .get("spec.configuration.s3Credentials", PLUGIN, &mut own)
        })
        .and_then(|c| {
            c.secret_access_key.get(
                "spec.configuration.s3Credentials.secretAccessKey",
                PLUGIN,
                &mut own,
            )
        })
        .and_then(|k| {
            filled(k.name.need(
                "spec.configuration.s3Credentials.secretAccessKey.name",
                PLUGIN,
                &mut own,
            ))
        });
    let retention = text(
        spec.map(|s| &s.retention_policy),
        "spec.retentionPolicy",
        &mut own,
    );
    let name = read.name();
    gaps.extend(own.into_iter().map(|gap| gap.of(name)));
    Store {
        name: name.to_owned(),
        destination,
        endpoint,
        secret,
        region: None,
        retention,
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

/// The application user and database the `initdb` bootstrap made, and the Secret with its
/// credentials: `None` when the bootstrap does not read, so neither is guessed.
struct Application {
    database: String,
    username: String,
    own_secret: Option<String>,
}

/// The `initdb` bootstrap of `spec`; the user and the database are `app` unless it says otherwise.
fn application(spec: &view::ClusterSpec, gaps: &mut Vec<ViewGap>) -> Application {
    let bootstrap = spec.bootstrap.get("spec.bootstrap", OPERATOR, gaps);
    let initdb = bootstrap.and_then(|b| b.initdb.get("spec.bootstrap.initdb", OPERATOR, gaps));
    let text = |field: Option<&Field<String>>, path: &str, gaps: &mut Vec<ViewGap>| {
        filled(field.and_then(|f| f.get(path, OPERATOR, gaps)))
    };
    let database = text(
        initdb.map(|i| &i.database),
        "spec.bootstrap.initdb.database",
        gaps,
    );
    let owner = text(
        initdb.map(|i| &i.owner),
        "spec.bootstrap.initdb.owner",
        gaps,
    );
    let own_secret = initdb
        .and_then(|i| i.secret.get("spec.bootstrap.initdb.secret", OPERATOR, gaps))
        .and_then(|s| {
            filled(
                s.name
                    .need("spec.bootstrap.initdb.secret.name", OPERATOR, gaps),
            )
        });
    let database = database.unwrap_or_else(|| "app".to_owned());
    Application {
        username: owner.unwrap_or_else(|| database.clone()),
        database,
        own_secret,
    }
}

/// One `Cluster` as a database, with its backups from the namespace's `ObjectStore`s,
/// `ScheduledBackup`s and `Backup`s. Runs are the newest twenty.
///
/// The store is the `ObjectStore` the `Cluster` names; else the one Zeabur names for it
/// ([`store_name`]), not yet in use, so a half-applied setup shows as such.
///
/// The objects are the cluster port's answers, read here through the views of the fields Zeabur
/// uses; the `Cluster` also stays as read for [`Database::object`], so an edit starts from every
/// field the cluster has.
///
/// A field that does not read leaves out only what needs it: without the instance count or the
/// conditions the state is unknown, without the plugin or the store's fields the backups are, and
/// the database's `message` and `backups.unread` say which field.
///
/// # Errors
///
/// When the cluster, or an object store it names, is not the shape of its kind at all. Its own
/// backups that are not stay in `backups` as rows marked unreadable.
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
    let cluster: view::Cluster = read(object, OPERATOR)?;
    let mut gaps = Gaps::default();
    if cluster.spec.is_none() {
        // Without a spec nothing is known of the connection or the backups either.
        for own in [&mut gaps.connection, &mut gaps.backups] {
            own.push(ViewGap::unset("spec", OPERATOR));
        }
    }
    let spec = cluster.spec.unwrap_or_default();
    let status = cluster.status.unwrap_or_default();
    let name = object.metadata.name.clone().unwrap_or_default();
    let barman = barman(&spec, &mut gaps.backups);
    // Only the stores this cluster names, so another cluster's unreadable one does not hide it.
    let wanted_store = barman.as_ref().and_then(|b| b.store.clone());
    let wanted_stores = [Some(store_name(&name)), wanted_store.clone()];
    let stores = stores
        .iter()
        .filter(|s| {
            s.metadata
                .name
                .as_ref()
                .is_some_and(|n| wanted_stores.iter().flatten().any(|w| w == n))
        })
        .map(|object| read(object, PLUGIN).map(|view| StoreRead { object, view }))
        .collect::<Result<Vec<_>, _>>()?;
    let conditions = conditions(&status, &mut gaps);
    let members = spec
        .instances
        .need("spec.instances", OPERATOR, &mut gaps.state)
        .copied();
    let ready = status
        .ready_instances
        .get("status.readyInstances", OPERATOR, &mut gaps.state)
        .copied()
        .unwrap_or(0);
    let phase = filled(status.phase.get("status.phase", OPERATOR, &mut gaps.shown));
    let primary = filled(status.current_primary.get(
        "status.currentPrimary",
        OPERATOR,
        &mut gaps.shown,
    ));
    let image = filled(status.image.get("status.image", OPERATOR, &mut gaps.shown)).or_else(|| {
        filled(
            spec.image_name
                .get("spec.imageName", OPERATOR, &mut gaps.shown),
        )
    });
    let version = image
        .as_deref()
        .and_then(databases::tag)
        .and_then(|t| t.split('-').next())
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_owned);
    let application = application(&spec, &mut gaps.connection);
    let own_secret = application.own_secret.clone();
    let app = app_user(
        &name,
        own_secret.as_deref(),
        &application.username,
        &application.database,
    );
    let service = filled(status.write_service.get(
        "status.writeService",
        OPERATOR,
        &mut gaps.connection,
    ))
    .unwrap_or_else(|| format!("{name}-rw"));
    let named = |wanted: &str| stores.iter().find(|s| s.name() == wanted);
    let store = match wanted_store.as_ref() {
        None => named(&store_name(&name)).map(|s| store(s, false, &mut gaps.backups)),
        Some(wanted) => Some(named(wanted).map_or_else(
            || Store {
                name: wanted.clone(),
                destination: None,
                endpoint: None,
                secret: None,
                region: None,
                retention: None,
                in_use: true,
            },
            |s| store(s, true, &mut gaps.backups),
        )),
    };
    let mut found = all_findings(namespace, scheduled, backups, Some(&name));
    let in_use = wanted_store.as_deref().and_then(named);
    let server = barman
        .as_ref()
        .and_then(|b| b.server.clone())
        .unwrap_or_else(|| name.clone());
    let has_backup = found.runs.iter().any(Run::stored)
        || in_use.is_some_and(|s| store_holds_backup(&server, s, &mut gaps.backups));
    newest(&mut found.runs, 20);
    let storage = spec.storage.get("spec.storage", OPERATOR, &mut gaps.shown);
    let storage_size = storage.and_then(|s| {
        filled(
            s.size
                .get("spec.storage.size", OPERATOR, &mut gaps.shown)
                .map(|q| &q.0),
        )
    });
    let storage_class = storage.and_then(|s| {
        filled(
            s.storage_class
                .get("spec.storage.storageClass", OPERATOR, &mut gaps.shown),
        )
    });
    let resources = spec
        .resources
        .get("spec.resources", OPERATOR, &mut gaps.shown)
        .and_then(|r| match serde_json::to_value(r) {
            Ok(value) => Some(value),
            Err(e) => {
                gaps.shown
                    .push(ViewGap::unread("spec.resources", OPERATOR, &e));
                None
            }
        });
    let members_known = members.is_some() && gaps.state.is_empty();
    let state = if members_known {
        state(
            &object.metadata,
            &conditions,
            phase.is_some(),
            members.unwrap_or(0),
            ready,
        )
    } else {
        State::Unknown
    };
    let store_created = in_use
        .and_then(|s| s.object.metadata.creation_timestamp.as_ref())
        .map(|t| t.0);
    let recovery_window = recovery_window(&spec, &conditions, &server, in_use, &mut gaps.backups);
    let archive_failure = archive_failure(&conditions, store.as_ref());
    let backups_unread = unique(&gaps.backups);
    let unread = unique(&[gaps.state, gaps.shown, gaps.connection.clone()].concat());
    let connected = gaps.connection.is_empty();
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
        message: filled(status.phase_reason.value()),
        phase,
        members: members.unwrap_or(0),
        ready,
        primary,
        version,
        image,
        storage: storage_size,
        storage_class,
        claims: Vec::new(),
        resources,
        connection: Connection {
            host: if connected {
                format!("{service}.{namespace}.svc")
            } else {
                String::new()
            },
            port: if connected { 5432 } else { 0 },
            database: connected.then(|| application.database.clone()),
            username: connected.then(|| application.username.clone()),
            secret: if connected {
                own_secret.unwrap_or_else(|| format!("{name}-app"))
            } else {
                String::new()
            },
            username_key: connected.then(|| "username".to_owned()),
            password_key: if connected {
                "password".to_owned()
            } else {
                String::new()
            },
            options: None,
        },
        app: app.filter(|_| connected),
        backups: Backups {
            ready: backups_unread.is_empty()
                && state == State::Ready
                && store.as_ref().is_some_and(|s| s.in_use)
                && backups_ready(&conditions, store_created, &found.runs),
            endpoints: store
                .iter()
                .filter(|s| s.destination.is_some())
                .map(|s| s.endpoint.clone())
                .collect(),
            store,
            schedules: found.schedules,
            runs: found.runs,
            stored: has_backup,
            recovery_window: recovery_window.filter(|_| backups_unread.is_empty()),
            archive_failure,
            unread: backups_unread,
        },
        created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(object),
        unmanaged: false,
        unread,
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

/// The cluster `object` is for, from its raw `spec.cluster.name`: an object that does not read
/// can still say whose it is. This is an edge: the object is the cluster port's answer.
fn cluster_of(object: &DynamicObject) -> Option<&str> {
    object
        .data
        .pointer("/spec/cluster/name")
        .and_then(serde_json::Value::as_str)
}

/// Why `object` does not read, as one message.
fn not_readable(object: &DynamicObject, gaps: &[ViewGap]) -> String {
    NotReadable {
        kind: object
            .types
            .as_ref()
            .map_or_else(String::new, |t| t.kind.clone()),
        name: object.metadata.name.clone().unwrap_or_default(),
        error: join(gaps),
    }
    .to_string()
}

/// Every schedule and run, of `only` cluster when given; the runs unsorted. An object that names
/// no cluster might be any cluster's: it stays, and does not read, so it is unreadable for each.
///
/// A schedule is unreadable when its schedule, its cluster or its `suspend` does not read: what
/// it covers is then not known. A run is when its cluster does not read; a status field that
/// does not read leaves out only that value, and the run's message says so.
#[expect(
    clippy::too_many_lines,
    reason = "the schedules, then the runs, each read top to bottom"
)]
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
        let mut gaps = Vec::new();
        let object_view = read::<view::ScheduledBackup>(object, OPERATOR);
        let fields = object_view.as_ref().ok().map(|view| {
            let spec = view.spec.as_ref();
            if spec.is_none() {
                gaps.push(ViewGap::unset("spec", OPERATOR));
            }
            let schedule = spec
                .and_then(|s| s.schedule.need("spec.schedule", OPERATOR, &mut gaps))
                .cloned();
            let cluster = spec
                .and_then(|s| s.cluster.need("spec.cluster", OPERATOR, &mut gaps))
                .and_then(|c| c.name.need("spec.cluster.name", OPERATOR, &mut gaps))
                .cloned();
            let suspend = spec
                .and_then(|s| s.suspend.get("spec.suspend", OPERATOR, &mut gaps))
                .copied()
                .unwrap_or(false);
            (schedule, cluster, suspend)
        });
        let (Some((schedule, cluster, paused)), true) = (fields, gaps.is_empty()) else {
            out.schedules.push(Schedule {
                object: link,
                name: format!("{namespace}/{object_name}"),
                provider: MODULE.id.to_owned(),
                targets: cluster_of(object)
                    .and_then(target_named)
                    .into_iter()
                    .collect(),
                unreadable: Some(
                    object_view
                        .as_ref()
                        .err()
                        .map_or_else(|| not_readable(object, &gaps), ToString::to_string),
                ),
                ..Schedule::default()
            });
            continue;
        };
        let (Some(cron), Some(target)) = (
            schedule.filter(|s| !s.is_empty()),
            cluster.as_deref().and_then(target_named),
        ) else {
            continue;
        };
        out.schedules.push(Schedule {
            object: link,
            name: format!("{namespace}/{object_name}"),
            provider: MODULE.id.to_owned(),
            cron,
            paused,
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
        let mut gaps = Vec::new();
        let object_view = read::<view::Backup>(object, OPERATOR);
        let cluster = object_view.as_ref().ok().and_then(|view| {
            if view.spec.is_none() {
                gaps.push(ViewGap::unset("spec", OPERATOR));
            }
            // Whether the run succeeded rests on the phase: one that does not read leaves the
            // run unreadable.
            if let Some(status) = &view.status {
                status.phase.get("status.phase", OPERATOR, &mut gaps);
            }
            view.spec
                .as_ref()
                .and_then(|s| s.cluster.need("spec.cluster", OPERATOR, &mut gaps))
                .and_then(|c| c.name.need("spec.cluster.name", OPERATOR, &mut gaps))
                .cloned()
        });
        let (Ok(view), true) = (&object_view, gaps.is_empty()) else {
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
                unreadable: Some(
                    object_view
                        .as_ref()
                        .err()
                        .map_or_else(|| not_readable(object, &gaps), ToString::to_string),
                ),
            });
            continue;
        };
        let Some(target) = cluster.as_deref().and_then(target_named) else {
            continue;
        };
        let status = view.status.as_ref();
        let mut unread = Vec::new();
        let mut text = |field: fn(&view::BackupStatus) -> &Field<String>, path: &str| {
            status
                .and_then(|s| field(s).get(path, OPERATOR, &mut unread))
                .cloned()
        };
        let phase = status.and_then(|s| s.phase.value()).cloned();
        let started = text(|s| &s.started_at, "status.startedAt");
        let stopped = text(|s| &s.stopped_at, "status.stoppedAt");
        let error = text(|s| &s.error, "status.error");
        let backup_id = text(|s| &s.backup_id, "status.backupId");
        let outcome = match phase.as_deref() {
            Some("completed") => Outcome::Succeeded,
            Some("failed" | "walArchivingFailing" | "invalid backup definition") => Outcome::Failed,
            Some("pending" | "started" | "running" | "finalizing") => Outcome::Running,
            None if status.is_none_or(|s| matches!(s.phase, Field::Absent)) => Outcome::Running,
            _ => Outcome::Unknown,
        };
        let time = |value: Option<String>, path: &str, unread: &mut Vec<ViewGap>| {
            value.and_then(|t| match t.parse() {
                Ok(time) => Some(time),
                Err(e) => {
                    unread.push(ViewGap::unread(path, OPERATOR, &e));
                    None
                }
            })
        };
        let started_at = time(started, "status.startedAt", &mut unread);
        let finished_at = time(stopped, "status.stoppedAt", &mut unread);
        let message = filled(error.as_ref())
            .or_else(|| (!unread.is_empty()).then(|| format!("Cannot tell: {}", join(&unread))));
        out.runs.push(Run {
            name: object_name,
            provider: MODULE.id.to_owned(),
            targets: vec![target],
            outcome,
            started_at,
            finished_at,
            message,
            restore_from: (outcome == Outcome::Succeeded)
                .then(|| filled(backup_id.as_ref()))
                .flatten(),
            object: link,
            unreadable: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use zeabur_model::ViewGapReason;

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
            State::Progressing
        );
        assert_eq!(
            state(serde_json::json!({
                "phase": "Cluster in healthy state",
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
            "spec": {"cluster": {"name": "db"}}, "status": 7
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
        assert_eq!(db.connection.secret, "cluster-example-app-user");
        assert!(db.resources.is_some());
        assert_eq!(db.backups.unread, Vec::<ViewGap>::new());
        let found = findings("shop", &[schedule], &[backup]);
        assert_eq!(found.schedules[0].cron, "0 0 0 * * *");
        assert_eq!(found.schedules[0].unreadable, None);
        assert_eq!(
            found.runs[0].targets,
            vec![target_named("pg-backup").unwrap()]
        );
        assert_eq!(found.runs[0].unreadable, None);
    }

    #[test]
    fn a_backup_the_operator_has_not_picked_up_yet_is_running() {
        let backup = |status: serde_json::Value| {
            let mut backup = object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                "metadata": {"name": "pg-1", "namespace": "shop"},
                "spec": {"cluster": {"name": "pg"}, "method": "plugin"}
            }));
            if !status.is_null() {
                backup.data["status"] = status;
            }
            backup
        };
        for status in [serde_json::Value::Null, serde_json::json!({})] {
            let found = findings("shop", &[], &[backup(status)]);
            assert_eq!(found.runs[0].outcome, Outcome::Running);
        }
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
                           {"type": "Ready", "status": "True", "observedGeneration": 4},
                           {"type": "ADifferentCondition", "status": "Unknown"}]}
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
        assert_eq!(found.runs[0].unreadable, None);
        assert_eq!(found.runs[0].outcome, Outcome::Unknown);
    }

    #[test]
    fn a_quantity_above_the_range_of_a_32_bit_integer_reads_as_a_number() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1, "storage": {"size": 10_000_000_000_u64}}
        }));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert_eq!(db.storage.as_deref(), Some("10000000000"));
        assert_eq!(db.message, None);
    }

    #[test]
    fn a_field_that_does_not_read_leaves_out_only_what_needs_it() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": "three", "plugins": "oops",
                     "storage": {"size": "5Gi", "storageClass": "longhorn"}},
            "status": {"phase": "Cluster in healthy state", "currentPrimary": "pg-1",
                       "image": "ghcr.io/cloudnative-pg/postgresql:18-standard-trixie"}
        }));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert_eq!(db.unreadable, None);
        assert_eq!(db.state, State::Unknown);
        assert!(
            db.unread.iter().any(|gap| gap.path == "spec.instances"
                && matches!(gap.reason, ViewGapReason::Unread { .. })),
            "{:?}",
            db.unread
        );
        assert_eq!(db.storage.as_deref(), Some("5Gi"));
        assert_eq!(db.storage_class.as_deref(), Some("longhorn"));
        assert_eq!(db.primary.as_deref(), Some("pg-1"));
        assert_eq!(db.version.as_deref(), Some("18"));
        assert_eq!(db.connection.host, "pg-rw.shop.svc");
        assert!(
            db.backups
                .unread
                .iter()
                .any(|gap| gap.path == "spec.plugins"
                    && matches!(gap.reason, ViewGapReason::Unread { .. })),
            "{:?}",
            db.backups.unread
        );
        assert!(!db.backups.ready);
    }

    #[test]
    fn a_bootstrap_that_does_not_read_gives_no_connection_to_guess() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1, "bootstrap": {"initdb": {"owner": 5}}}
        }));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert_eq!(db.connection.username, None);
        assert_eq!(db.connection.secret, "");
        assert!(db.app.is_none());
        assert!(
            db.unread
                .iter()
                .any(|gap| gap.path == "spec.bootstrap.initdb.owner"),
            "{:?}",
            db.unread
        );
    }

    #[test]
    fn a_schedule_whose_pause_does_not_read_is_unreadable_and_a_run_keeps_its_other_values() {
        let schedule = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "pg"}, "suspend": "yes"}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "pg"}},
            "status": {"phase": "completed", "startedAt": 5, "stoppedAt": "2026-12-01T10:00:00Z",
                       "backupId": "20261201T100000"}
        }));
        let found = findings("shop", &[schedule], &[backup]);
        let error = found.schedules[0].unreadable.as_deref().unwrap();
        assert!(
            error.contains("spec.suspend (CloudNativePG v1.30.1)"),
            "{error}"
        );
        let run = &found.runs[0];
        assert_eq!(run.unreadable, None);
        assert_eq!(run.outcome, Outcome::Succeeded);
        assert!(run.finished_at.is_some());
        assert_eq!(run.restore_from.as_deref(), Some("20261201T100000"));
        assert!(run.message.as_deref().unwrap().contains("status.startedAt"));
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
        assert!(found.schedules[0].unreadable.is_some());
        assert_eq!(found.runs.len(), 1);
        assert!(found.runs[0].unreadable.is_some());
    }

    #[test]
    fn a_store_without_its_destination_leaves_the_backups_unknown() {
        let pg = |name: &str| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1, "storage": {"size": "1Gi"},
                         "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": name}}]},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                           "conditions": [
                    {"type": "ContinuousArchiving", "status": "True", "lastTransitionTime": "2026-10-22T16:02:32Z"},
                    {"type": "Ready", "status": "True", "lastTransitionTime": "2026-10-22T16:02:41Z"}]}
            }))
        };
        for spec in [
            serde_json::json!(null),
            serde_json::json!({}),
            serde_json::json!({"configuration": {}}),
        ] {
            let store = object(serde_json::json!({
                "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                "metadata": {"name": "pg-backups", "namespace": "shop"},
                "spec": spec
            }));
            let db = database("shop", &pg("pg-backups"), &[store], &[], &[]);
            assert!(!db.backups.ready, "{spec}");
            assert!(
                db.backups
                    .unread
                    .iter()
                    .any(|gap| gap.reason == ViewGapReason::Unset
                        && gap.object.as_deref() == Some("pg-backups")),
                "{:?}",
                db.backups.unread
            );
        }
    }

    #[test]
    fn a_credentials_reference_without_a_name_leaves_the_backups_unknown() {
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
        let store = object(serde_json::json!({
            "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
            "metadata": {"name": "pg-backups", "namespace": "shop"},
            "spec": {"configuration": {"destinationPath": "s3://b/p",
                                       "s3Credentials": {"secretAccessKey": {"key": "K"}}}}
        }));
        let db = database("shop", &pg, &[store], &[], &[]);
        assert!(
            db.backups.unread.iter().any(|gap| gap.path
                == "spec.configuration.s3Credentials.secretAccessKey.name"
                && gap.reason == ViewGapReason::Unset),
            "{:?}",
            db.backups.unread
        );
    }

    #[test]
    fn an_unreadable_recovery_window_or_secret_name_is_not_taken_as_none() {
        let pg = |initdb: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop"},
                "spec": {"instances": 1, "storage": {"size": "1Gi"}, "bootstrap": {"initdb": initdb},
                         "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": "pg-backups"}}]},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1, "currentPrimary": "pg-1"}
            }))
        };
        let store = |window: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                "metadata": {"name": "pg-backups", "namespace": "shop"},
                "spec": {"configuration": {"destinationPath": "s3://b/p"}},
                "status": {"serverRecoveryWindow": {"pg": window}}
            }))
        };
        let db = database(
            "shop",
            &pg(serde_json::json!({})),
            &[store(serde_json::json!({"lastSuccessfulBackupTime": 5}))],
            &[],
            &[],
        );
        assert!(!db.backups.stored);
        assert!(
            db.backups
                .unread
                .iter()
                .any(|gap| gap.path.ends_with("lastSuccessfulBackupTime")
                    && matches!(gap.reason, ViewGapReason::Unread { .. })),
            "{:?}",
            db.backups.unread
        );
        let db = database(
            "shop",
            &pg(serde_json::json!({"secret": {}})),
            &[],
            &[],
            &[],
        );
        assert!(db.app.is_none());
        assert_eq!(db.connection.secret, "");
        assert!(
            db.unread
                .iter()
                .any(|gap| gap.path == "spec.bootstrap.initdb.secret.name"
                    && gap.reason == ViewGapReason::Unset),
            "{:?}",
            db.unread
        );
    }

    #[test]
    fn a_cluster_without_a_spec_leaves_the_connection_and_the_backups_unknown() {
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"}
        }));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.connection.secret, "");
        assert!(
            db.backups
                .unread
                .iter()
                .any(|gap| gap.path == "spec" && gap.reason == ViewGapReason::Unset),
            "{:?}",
            db.backups.unread
        );
    }

    #[test]
    fn a_run_whose_phase_does_not_read_and_a_plugin_without_a_name_are_not_taken_as_none() {
        let backup = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-1", "namespace": "shop"},
            "spec": {"cluster": {"name": "pg"}}, "status": {"phase": 7}
        }));
        let found = findings("shop", &[], &[backup]);
        assert!(found.runs[0].unreadable.is_some());
        let cluster = object(serde_json::json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop"},
            "spec": {"instances": 1, "plugins": [{"isWALArchiver": true,
                     "parameters": {"barmanObjectName": "pg-backups"}}]}
        }));
        let db = database("shop", &cluster, &[], &[], &[]);
        assert!(
            db.backups
                .unread
                .iter()
                .any(|gap| gap.path == "spec.plugins[].name" && gap.reason == ViewGapReason::Unset),
            "{:?}",
            db.backups.unread
        );
    }
}
