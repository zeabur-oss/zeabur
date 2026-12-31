//! The databases capability: the database clusters an operator runs in a project, how they are,
//! how to connect, and their backups, whichever operator runs them.
//!
//! Each provider ([`crate::cloudnative_pg`] for PostgreSQL, [`crate::percona_mongodb`] and
//! [`crate::mongodb_kubernetes`] for MongoDB, [`crate::moco`] for MySQL,
//! [`crate::mariadb_operator`] for MariaDB and [`crate::dragonfly`] for Dragonfly) turns its own
//! objects into the shared view below. What is
//! shared is what a person asks of any database: is it up, how many members are ready, which one
//! takes writes, which version, where to connect and as whom, and whether it is backed up. The rest
//! (replication settings, extensions, sharding) stays with each provider's objects.
//!
//! [`PROVIDERS`] describes each provider as data: the object it runs a database as, the other
//! objects its databases are read with, and the function that turns them into a [`Database`].
//!
//! Connection details are read from the objects' spec and status, not from a Secret: a viewer
//! may not read Secrets, and the host, port, database and user are not secret. The Secret that
//! holds the password is named, so the interface can reveal it as the person when asked.

use std::collections::BTreeMap;

use k8s_openapi::api::batch::v1::{Job, JobCondition};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use k8s_openapi::jiff::Timestamp;
use kube::Resource;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::adapters::Conventions;
pub(crate) use zeabur_model::adapters::images::tag;
use zeabur_model::kernel::names::LABEL_DATABASE;
use zeabur_model::kernel::quantity::bytes;
use zeabur_model::readiness::{self, Condition, Readiness, Reason};
use zeabur_model::{Provenance, ServiceStatus, Status, StatusWord};
use zeabur_plan::ResourceRef;

use crate::backups::{
    Findings, Location, Outcome, Recorded, Run, Schedule, Target, TargetKind, Unread,
};
use crate::changes::{Edit, NoChange, edit_spec};
use crate::database_backups::BackupChanges;
use crate::database_restore::Restore;
use crate::database_standing::{Abilities, Standing};
use crate::merge_patch::{diff, object, spec_of};
use crate::{Module, Read};

#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`)"
)]
type ListedObject = DynamicObject;

#[expect(
    clippy::disallowed_types,
    reason = "the provider's object as the operator stores it"
)]
type StoredJson = serde_json::Value;

/// `batch/v1` `Job`, in the project's namespace: MOCO and mariadb-operator take each backup in a
/// Job.
pub const JOBS: Read = Read {
    group: "batch",
    version: "v1",
    resource: "jobs",
    kind: "Job",
};

/// The annotation naming the database a restored one was made from.
pub const RESTORED_FROM: &str = "zeabur.com/restored-from";
/// The annotation naming the backup a restored database was made from.
pub const RESTORED_BACKUP: &str = "zeabur.com/restored-backup";
/// The annotation holding when that backup was taken, RFC 3339.
pub const RESTORED_TIME: &str = "zeabur.com/restored-time";

/// A database engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseEngine)]
pub enum Engine {
    /// PostgreSQL.
    Postgresql,
    /// MongoDB.
    Mongodb,
    /// MySQL.
    Mysql,
    /// MariaDB.
    Mariadb,
    /// Dragonfly, which speaks the Redis protocol.
    Dragonfly,
}

/// The objects of a project a provider's databases are read with, by the resource read.
///
/// Edge: holds the generic lists ([`crate::Reading::Objects`]) a provider reads its databases with.
#[derive(Debug, Default)]
#[expect(
    clippy::disallowed_types,
    reason = "holds the generic lists (`crate::Reading::Objects`) a provider reads its databases with"
)]
pub struct Objects(Vec<(Read, Vec<DynamicObject>)>);

/// Edge: holds the generic lists ([`crate::Reading::Objects`]) a provider reads its databases with.
impl Objects {
    /// Adds the objects `read` gave.
    #[expect(
        clippy::disallowed_types,
        reason = "a module reads any kind through the generic list path"
    )]
    pub fn insert(&mut self, read: Read, objects: Vec<DynamicObject>) {
        self.0.push((read, objects));
    }

    /// The objects `read` gave; none when it was not read.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "a module reads any kind through the generic list path"
    )]
    pub fn of(&self, read: &Read) -> &[DynamicObject] {
        self.0
            .iter()
            .find(|(r, _)| r == read)
            .map_or(&[], |(_, objects)| objects)
    }
}

/// An operator Zeabur reads databases from.
#[derive(Debug, Clone, Copy)]
pub struct DatabaseProvider {
    /// Its module.
    pub module: &'static Module,
    /// The engine it runs.
    pub engine: Engine,
    /// The object it runs a database as.
    pub clusters: Read,
    /// The other objects of the project its databases are read with: their backups, backup
    /// policies and the Jobs that take backups.
    pub with: &'static [Read],
    /// One of its databases, in a namespace, from its object and the objects of `with`; an error
    /// when one of them does not read as its kind.
    ///
    /// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
    /// kind, so one that does not read is named.
    pub database: fn(&str, &ListedObject, &Objects) -> Result<Database, crate::NotReadable>,
    /// Zeabur shows its databases and edits their YAML, but does not create, delete, back up,
    /// restore or export them.
    pub unmanaged: bool,
    /// The operator restarts a database's pods when the `kubectl.kubernetes.io/restartedAt`
    /// annotation on its object changes, as `kubectl cnpg restart` sets it [cnpg-restart], so
    /// Zeabur restarts a database by setting it.
    ///
    /// [cnpg-restart]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/internal/cmd/plugin/restart/restart.go
    pub restart: bool,
    /// The changes to its databases' backups; none when Zeabur does not back them up.
    pub backups: Option<BackupChanges>,
    /// Makes a new database from a backup of one of its databases, or from a time.
    pub restore: Option<Restore>,
    /// Gives a database another shape.
    pub resize: Option<Resize>,
    /// The server image Zeabur upgrades; none when the operator chooses it.
    pub server: Option<ServerImage>,
}

/// The server image of an operator's databases, which follows the catalog's.
#[derive(Debug, Clone, Copy)]
pub struct ServerImage {
    /// The catalog template whose image it follows.
    pub template: &'static str,
    /// The image that a database's object runs.
    pub of: fn(&StoredJson) -> Option<String>,
    /// Gives a database an image.
    pub set: fn(&Database, &str) -> Edit,
}

/// The edit that gives a database a shape; none when it has it.
pub type Resize = fn(&Database, Shape<'_>) -> Edit;

/// What a database is resized to.
#[derive(Debug)]
pub struct Shape<'a> {
    /// How many members it runs.
    pub members: i64,
    /// What each member asks for and may use, as a container's `resources`; none leaves it.
    pub resources: Option<StoredJson>,
    /// The limits in `resources`.
    pub limits: Option<&'a BTreeMap<String, String>>,
    /// Each member's storage.
    pub storage: &'a str,
}

/// `v1` `Secret`, in the project's namespace.
const SECRETS: Read = Read {
    group: "",
    version: "v1",
    resource: "secrets",
    kind: "Secret",
};

/// `v1` `ServiceAccount`, in the project's namespace.
const SERVICE_ACCOUNTS: Read = Read {
    group: "",
    version: "v1",
    resource: "serviceaccounts",
    kind: "ServiceAccount",
};

/// What Zeabur makes for a database besides its object.
///
/// Each is labelled `zeabur.com/database` with the database's name: passwords and keys, the
/// ServiceAccount and Job MOCO's backups and app user run as, where backups go, their schedules,
/// runs and restores.
pub static MADE: [Read; 12] = [
    SECRETS,
    SERVICE_ACCOUNTS,
    JOBS,
    crate::cloudnative_pg::OBJECT_STORES,
    crate::cloudnative_pg::SCHEDULED_BACKUPS,
    crate::cloudnative_pg::BACKUPS,
    crate::moco::BACKUP_POLICIES,
    crate::mariadb_operator::BACKUPS,
    crate::mariadb_operator::RESTORES,
    crate::mariadb_operator::SQL_JOBS,
    crate::percona_mongodb::BACKUPS,
    crate::percona_mongodb::RESTORES,
];

/// Every database provider, in a fixed order.
pub static PROVIDERS: [DatabaseProvider; 6] = [
    DatabaseProvider {
        module: &crate::cloudnative_pg::MODULE,
        engine: Engine::Postgresql,
        clusters: crate::cloudnative_pg::CLUSTERS,
        with: &[
            crate::cloudnative_pg::OBJECT_STORES,
            crate::cloudnative_pg::SCHEDULED_BACKUPS,
            crate::cloudnative_pg::BACKUPS,
        ],
        database: |namespace, cluster, with| {
            use crate::cloudnative_pg::{BACKUPS, OBJECT_STORES, SCHEDULED_BACKUPS, database};
            database(
                namespace,
                cluster,
                with.of(&OBJECT_STORES),
                with.of(&SCHEDULED_BACKUPS),
                with.of(&BACKUPS),
            )
        },
        unmanaged: false,
        restart: true,
        backups: Some(BackupChanges {
            set_up: crate::cloudnative_pg::writes::set_up_backups,
            stop: crate::cloudnative_pg::writes::stop_backups,
            now: Some(crate::cloudnative_pg::writes::back_up_now),
            record: Some(crate::cloudnative_pg::BACKUPS),
        }),
        restore: Some(crate::cloudnative_pg::writes::restored),
        resize: Some(|database, s| {
            database.edit(|spec| {
                crate::cloudnative_pg::writes::reshape(spec, s.members, s.resources, s.storage);
            })
        }),
        server: None,
    },
    DatabaseProvider {
        module: &crate::percona_mongodb::MODULE,
        engine: Engine::Mongodb,
        clusters: crate::percona_mongodb::CLUSTERS,
        with: &[
            crate::percona_mongodb::BACKUPS,
            crate::percona_mongodb::RESTORES,
        ],
        database: |namespace, cluster, with| {
            use crate::percona_mongodb::{BACKUPS, RESTORES, database};
            database(namespace, cluster, with.of(&BACKUPS), with.of(&RESTORES))
        },
        unmanaged: false,
        restart: false,
        backups: Some(BackupChanges {
            set_up: crate::percona_mongodb::writes::set_up_backups,
            stop: crate::percona_mongodb::writes::stop_backups,
            now: Some(crate::percona_mongodb::writes::back_up_now),
            record: None,
        }),
        restore: Some(crate::percona_mongodb::writes::restored),
        resize: Some(|database, s| {
            database.edit(|spec| {
                crate::percona_mongodb::writes::reshape(
                    spec,
                    s.members,
                    s.resources,
                    s.storage,
                    database.storage.as_deref(),
                );
            })
        }),
        server: Some(ServerImage {
            template: "mongodb",
            of: crate::percona_mongodb::writes::image,
            set: crate::percona_mongodb::writes::set_image,
        }),
    },
    DatabaseProvider {
        module: &crate::mongodb_kubernetes::MODULE,
        engine: Engine::Mongodb,
        clusters: crate::mongodb_kubernetes::CLUSTERS,
        with: &[],
        database: |namespace, cluster, _| crate::mongodb_kubernetes::database(namespace, cluster),
        unmanaged: true,
        restart: false,
        backups: None,
        restore: None,
        resize: None,
        server: None,
    },
    DatabaseProvider {
        module: &crate::moco::MODULE,
        engine: Engine::Mysql,
        clusters: crate::moco::CLUSTERS,
        with: &[crate::moco::BACKUP_POLICIES, JOBS],
        database: |namespace, cluster, with| {
            use crate::moco::{BACKUP_POLICIES, database};
            database(
                namespace,
                cluster,
                with.of(&BACKUP_POLICIES),
                with.of(&JOBS),
            )
        },
        unmanaged: false,
        restart: false,
        backups: Some(BackupChanges {
            set_up: crate::moco::writes::set_up_backups,
            stop: crate::moco::writes::stop_backups,
            now: None,
            record: None,
        }),
        restore: Some(crate::moco::writes::restored),
        resize: Some(|database, s| {
            database
                .edit(|spec| crate::moco::writes::reshape(spec, s.members, s.resources, s.storage))
        }),
        server: Some(ServerImage {
            template: "mysql",
            of: crate::moco::writes::image,
            set: crate::moco::writes::set_image,
        }),
    },
    DatabaseProvider {
        module: &crate::mariadb_operator::MODULE,
        engine: Engine::Mariadb,
        clusters: crate::mariadb_operator::SERVERS,
        with: &[crate::mariadb_operator::BACKUPS, JOBS],
        database: |namespace, server, with| {
            use crate::mariadb_operator::{BACKUPS, database};
            database(namespace, server, with.of(&BACKUPS), with.of(&JOBS))
        },
        unmanaged: false,
        restart: false,
        backups: Some(BackupChanges {
            set_up: crate::mariadb_operator::writes::set_up_backups,
            stop: crate::mariadb_operator::writes::stop_backups,
            now: Some(crate::mariadb_operator::writes::back_up_now),
            record: None,
        }),
        restore: Some(crate::mariadb_operator::writes::restored),
        resize: Some(|database, s| {
            database.edit(|spec| {
                crate::mariadb_operator::writes::reshape(spec, s.members, s.resources, s.storage);
            })
        }),
        server: Some(ServerImage {
            template: "mariadb",
            of: crate::mariadb_operator::writes::image,
            set: crate::mariadb_operator::writes::set_image,
        }),
    },
    DatabaseProvider {
        module: &crate::dragonfly::MODULE,
        engine: Engine::Dragonfly,
        clusters: crate::dragonfly::STORES,
        with: &[],
        database: |namespace, store, _| crate::dragonfly::database(namespace, store),
        unmanaged: false,
        restart: false,
        backups: None,
        restore: None,
        resize: Some(crate::dragonfly::writes::resized),
        server: None,
    },
];

impl DatabaseProvider {
    /// The provider whose databases of `engine` Zeabur manages.
    #[must_use]
    pub fn managed(engine: Engine) -> Option<&'static Self> {
        PROVIDERS
            .iter()
            .find(|p| p.engine == engine && !p.unmanaged)
    }

    /// The provider whose database object is a `resource` of `group`.
    #[must_use]
    pub fn of_resource(group: &str, resource: &str) -> Option<&'static Self> {
        PROVIDERS
            .iter()
            .find(|p| p.clusters.group == group && p.clusters.resource == resource)
    }

    /// The provider whose database object `api_version` and `kind` name.
    #[must_use]
    pub fn of(api_version: &str, kind: &str) -> Option<&'static Self> {
        PROVIDERS.iter().find(|p| {
            p.clusters.kind == kind
                && api_version
                    .strip_prefix(p.clusters.group)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

/// How a database is: the server's own conclusion from its readiness, or its operator's phase,
/// joined with its member counts and a pause. Sent as the [`ServiceStatus`] of [`State::status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Every member is ready.
    Ready,
    /// Being created, scaled, upgraded or switched over.
    Progressing,
    /// Serving, with fewer members ready than asked for.
    Degraded,
    /// The operator reports a failure, or no member is ready.
    Failed,
    /// Paused or stopped on purpose.
    Paused,
    /// The status says nothing Zeabur can read yet.
    Unknown,
}

impl State {
    /// The health a service in this state has: paused and unknown count as idle.
    #[must_use]
    pub const fn health(self) -> zeabur_model::Health {
        match self {
            Self::Ready => zeabur_model::Health::Ok,
            Self::Progressing => zeabur_model::Health::Progress,
            Self::Degraded => zeabur_model::Health::Warn,
            Self::Failed => zeabur_model::Health::Fail,
            Self::Paused | Self::Unknown => zeabur_model::Health::Idle,
        }
    }

    /// The status a database in this state sends: the same shape a service sends.
    #[must_use]
    pub const fn status(self) -> ServiceStatus {
        ServiceStatus {
            health: self.health(),
            word: match self {
                Self::Ready => StatusWord::Ready,
                Self::Progressing => StatusWord::RollingOut,
                Self::Degraded => StatusWord::Degraded,
                Self::Failed => StatusWord::Failed,
                Self::Paused => StatusWord::Paused,
                Self::Unknown => StatusWord::Unknown,
            },
            reason: None,
            cause: None,
        }
    }
}

/// Where and as whom to connect, inside the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseConnection)]
pub struct Connection {
    /// The Service's in-cluster DNS name.
    pub host: String,
    /// The port.
    pub port: u16,
    /// The database to connect to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// The user name, when the spec says it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The Secret holding the credentials, in the project.
    pub secret_name: String,
    /// The Secret's key holding the user name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username_key: Option<String>,
    /// The Secret's key holding the password.
    pub password_key: String,
    /// Extra connection-string options (`replicaSet=rs0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<String>,
}

/// A database user for applications, and the Secret key holding its password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseAppUser)]
pub struct AppUser {
    /// The user name.
    pub username: String,
    /// The database it may use, and authenticates against; absent when it may make its own
    /// (MOCO's `moco-writable`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// The Secret holding its password, in the project.
    pub secret_name: String,
    /// The Secret's key holding the password.
    pub password_key: String,
}

/// Where backups go: an S3-compatible bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackupStore)]
pub struct Store {
    /// The object naming the target: an `ObjectStore`, or a storage of the database object.
    pub name: String,
    /// The bucket and path (`s3://bucket/path`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// The endpoint URL, when not AWS S3's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// The Secret holding the access keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
    /// The bucket's region, when the store names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// How long backups are kept, as the provider writes it (`30d`, or a count).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention: Option<String>,
    /// The database uses this store for its backups (PostgreSQL: its WAL archive).
    pub in_use: bool,
}

impl Store {
    /// Where the backups go; none when that did not read.
    #[must_use]
    pub fn location(&self) -> Option<Location> {
        Some(Location {
            destination: self.destination.clone()?,
            endpoint: self.endpoint.clone(),
        })
    }
}

/// A database's backups.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackups)]
pub struct Backups {
    /// Where they go, when set up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store: Option<Store>,
    /// The endpoint of every store the database's backups may be in, `None` for AWS S3; empty
    /// when no store could be read. Not sent: deleting a project reads it.
    #[serde(skip)]
    pub endpoints: Vec<Option<String>>,
    /// MariaDB schedules by name, including paused ones a move can resume. Not sent.
    #[serde(skip)]
    pub mariadb: BTreeMap<String, crate::mariadb_operator::crd::BackupSpec>,
    /// The schedules that back it up.
    pub schedules: Vec<Schedule>,
    /// Its backups, newest first.
    pub runs: Vec<Run>,
    /// A store holds a backup of it: one of all its runs, not only those in `runs`, stored one,
    /// or the store says it holds one. Not sent: deleting a project reads it.
    #[serde(skip)]
    pub stored: bool,
    /// A backup can start now: the database runs with its store. False between setting up
    /// backups and the operator restarting the members with them.
    pub ready: bool,
    /// Where and when they go, worked out by [`crate::database_backups::Current::of`] when the
    /// project's databases are listed; absent while there is no store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<crate::database_backups::Current>,
    /// How they stand, worked out by [`crate::database_standing::standing`] when the project's
    /// databases are listed.
    pub standing: Standing,
    /// The times a new database can start from, for an engine that archives its write-ahead
    /// log. Not sent: [`Standing`] says them.
    #[serde(skip)]
    pub recovery_window: Option<RecoveryWindow>,
    /// The archive of the write-ahead log fails; absent when it works or has not started.
    /// `ready` is false then, and this tells it apart from a database that is still starting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_failure: Option<ArchiveFailure>,
    /// The fields of the database or of its store that do not read, so what backups can do is not
    /// known. The answers above that need them are then empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

/// Why a database cannot archive its write-ahead log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseArchiveFailure)]
pub struct ArchiveFailure {
    /// What the operator says, as the last archive attempt reported it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The bucket and path the database archives to (`s3://bucket/path`), so a wrong bucket name
    /// shows. The S3 error itself is not in any Kubernetes object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// When archiving began to fail.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
}

/// The times a new database can recover to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryWindow {
    /// The earliest time: when the oldest backup in the store finished. `None` when the operator
    /// does not say which backups the store still has.
    pub earliest_at: Option<Timestamp>,
    /// The newest time is this many seconds before now: the archive may not hold the most
    /// recent writes yet.
    pub lag_seconds: u64,
    /// When the log in the store ends, such as when archiving began to fail: the newest time is
    /// counted from then, not from now.
    pub stopped_at: Option<Timestamp>,
    /// The first event after `earliest_at` that can leave a gap in the log.
    pub archive_break: Option<ArchiveBreak>,
}

/// The first possible gap in the recovery window. One interval covers all known breaks.
/// Individual backups can still be restored by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseArchiveBreak)]
pub struct ArchiveBreak {
    /// What happened.
    pub reason: ArchiveBreakReason,
    /// When.
    pub at: Timestamp,
    /// The finish time of the first usable backup that began after the last break, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete_from: Option<Timestamp>,
}

/// What can leave a gap in a database's log archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseArchiveBreakReason)]
pub enum ArchiveBreakReason {
    /// Another instance became the primary: what the old one had not archived may be lost.
    PrimaryChanged,
    /// The backup schedule or where the backups go was edited: while backups are off, nothing is
    /// archived, and what was archived in another place is not in this one.
    ScheduleChanged,
    /// Backups went to another place: the log from the last backup in the old place to the first in
    /// the new one is in neither with a backup to start from.
    NewPlace,
}

/// How far a restore into a new database is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseRestoreStage)]
pub enum RestoreStage {
    /// The database is being made, or the backup is not all in it yet.
    Restoring,
    /// The data is in it, and it runs.
    Restored,
    /// The restore or the new database failed.
    Failed,
    /// The database runs, and nothing says whether the data is in it.
    Unknown,
}

/// Whether a MongoDB 8 has the per-thread caches it needs to start on Linux 6.19 and later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PerThreadCaches {
    /// Every replica set has them.
    Set,
    /// A replica set does not.
    Missing,
}

/// Every restore of the backup into the new database failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseRestoreFailure)]
pub struct RestoreFailure {
    /// Why the newest one failed, in the operator's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The object that restores the same backup again. Not sent.
    #[serde(skip)]
    // Edge: a new object with the failed one's spec, whatever it holds.
    pub again: Option<StoredJson>,
}

/// A reason a restore failed that a person can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseRestoreCause)]
pub enum RestoreCause {
    /// The bucket has no backup from `takenAt` or before.
    NoEarlierBackup,
}

/// The backup a database was made from, as Zeabur noted it on the object when it planned the
/// restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseRestored)]
pub struct Restored {
    /// The database the backup is of.
    pub from: String,
    /// How far the restore is.
    pub stage: RestoreStage,
    /// Why the operator's restore result could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<Status>,
    /// Why the backup is not in it, when a restore can be planned again
    /// (`…/restore/again/plan`): the database is there, and only its restore failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<RestoreFailure>,
    /// Why the restore failed, when its log says a reason Zeabur knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<RestoreCause>,
    /// The backup's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    /// When the backup was taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken_at: Option<Timestamp>,
}

/// A terminal in a database: the engine's own shell, signed in where the container holds a
/// password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseShell {
    /// The member that takes writes when it is known, else the first.
    pub pod: String,
    /// The server's container.
    pub container: String,
    /// The command, one argument each.
    pub command: Vec<String>,
}

/// One database cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Database {
    /// The object it is read from.
    pub origin: zeabur_model::ObjectReference,
    /// The engine.
    pub engine: Engine,
    /// The provider (module id).
    pub provider: String,
    /// The object's `apiVersion`.
    pub api_version: String,
    /// The API group of `apiVersion`.
    pub api_group: String,
    /// The version of `apiVersion`, without its group.
    pub api_group_version: String,
    /// The object's kind.
    pub kind: String,
    /// The object's plural resource name.
    pub resource: String,
    /// Its name.
    pub name: String,
    /// The name to show in place of `name`, from the object's display-name annotation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Which tool manages the object, if any.
    pub provenance: Provenance,
    /// The group it is listed in, from its labels as a workload's
    /// ([`zeabur_model::adapters::group::group_with`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// How it is, for its status dot and word.
    #[serde(rename = "status", serialize_with = "serialize_status")]
    #[schema(value_type = ServiceStatus)]
    pub state: State,
    /// Its kstatus readiness; `None` for an operator that writes only a phase.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// Its `status.conditions`, as the operator writes them.
    pub conditions: Vec<Condition>,
    /// The operator's own words for it (`Cluster in healthy state`, `ready`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The operator's message, when it says why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Members asked for.
    pub members: i64,
    /// Members ready.
    pub ready: i64,
    /// The member taking writes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    /// The server version, as reported, else from the image tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// A newer patch release of this line available from the catalog, on request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch_version: Option<String>,
    /// Whether its operator moves it to newer patch releases on its own; absent for an operator
    /// that has no such setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic_updates: Option<bool>,
    /// The server image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The size of each member's volume, as asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
    /// The `StorageClass` of each member's volume, as asked for; absent for the cluster's
    /// default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// The PersistentVolumeClaims it owns, by name, along owner references;
    /// empty when they cannot be read.
    pub claims: Vec<String>,
    /// CPU and memory each member asks for and may use, as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    // Edge: shown as the operator stores them, so a quantity keeps its number or string form.
    pub resources: Option<StoredJson>,
    /// Where and as whom to connect.
    pub connection: Connection,
    /// The user a service connects as; absent when the database has none (a MongoDB without
    /// `spec.users`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<AppUser>,
    /// Its backups.
    pub backups: Backups,
    /// What Zeabur can do with its backups; absent when it does not back the database up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_abilities: Option<Abilities>,
    /// Where a terminal opens in it, and what runs there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<DatabaseShell>,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// Whether each replica set of a MongoDB 8 that Zeabur manages has per-thread caches; absent
    /// for another database.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_thread_caches: Option<PerThreadCaches>,
    /// The object as written, without `status` and `managedFields`: what an edit (turning
    /// backups on) and a restored copy start from, so they change only what they name. Not sent.
    #[serde(skip)]
    // Edge: the object of the provider's kind, as written, for edits.
    pub object: StoredJson,
    /// The pods it owns, by name, along owner references; empty when they
    /// cannot be read.
    pub pods: Vec<zeabur_model::PodSummary>,
    /// The backup it was restored from, when Zeabur made it from one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restored: Option<Restored>,
    /// Zeabur shows it and edits its YAML, but does not create, delete, back up, restore or
    /// export it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmanaged: bool,
    /// The fields that do not read, each leaving out only what needs it: the state without the
    /// instance count, the connection without the bootstrap, a shown value without its field.
    /// When the object does not match its definition at all, the error names no field and
    /// everything else is empty: the row stands for an object that is there, not for a healthy
    /// one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

/// Signs `mongosh` in with the users Secret that the Percona Operator mounts in each member.
const PERCONA_SHELL: &str = "mongosh \
    -u \"$(cat /etc/users-secret/MONGODB_DATABASE_ADMIN_USER)\" \
    -p \"$(cat /etc/users-secret/MONGODB_DATABASE_ADMIN_PASSWORD)\" \
    --authenticationDatabase admin";

impl Database {
    /// The edit of its object that `change` makes, read as `T`; none when nothing changes.
    ///
    /// # Errors
    ///
    /// When the object does not read as `T`.
    pub fn edit<T>(&self, change: impl FnOnce(&mut T)) -> Edit
    where
        T: Serialize + DeserializeOwned + Default + Clone,
    {
        self.try_edit(|spec| {
            change(spec);
            Ok(())
        })
    }

    /// [`Self::edit`] with a `change` that can fail.
    ///
    /// # Errors
    ///
    /// When `change` fails, or the object does not read as `T`.
    pub fn try_edit<T>(&self, change: impl FnOnce(&mut T) -> Result<(), serde_json::Error>) -> Edit
    where
        T: Serialize + DeserializeOwned + Default + Clone,
    {
        let patch = || {
            let before: T = spec_of(&self.object)?;
            let mut after = before.clone();
            change(&mut after)?;
            Ok(diff(&object(&after)?, &object(&before)?))
        };
        let resource = ResourceRef {
            group: self.api_group.clone(),
            version: self.api_group_version.clone(),
            resource: self.resource.clone(),
        };
        let patch = patch().map_err(NoChange::unwritten(&self.kind))?;
        edit_spec(resource, &self.kind, &self.name, patch)
    }

    /// The terminal of this database, for a cluster Zeabur could read.
    #[must_use]
    pub fn terminal(&self) -> DatabaseShell {
        let name = &self.name;
        let community = self.provider == crate::mongodb_kubernetes::MODULE.id;
        let (first, container, command) = match self.engine {
            Engine::Postgresql => {
                let database = self.connection.database.as_deref().unwrap_or("app");
                (format!("{name}-1"), "postgres", vec!["psql", database])
            }
            Engine::Mongodb if community => {
                return DatabaseShell {
                    pod: format!("{name}-0"),
                    container: "mongod".to_owned(),
                    command: self.community_shell(),
                };
            }
            Engine::Mongodb => (
                format!("{name}-rs0-0"),
                "mongod",
                vec!["bash", "-c", PERCONA_SHELL],
            ),
            // MOCO's container holds no password, so `mysql` asks for `moco-writable`'s.
            Engine::Mysql => (
                format!("moco-{name}-0"),
                "mysqld",
                vec!["mysql", "-h", "127.0.0.1", "-u", "moco-writable", "-p"],
            ),
            Engine::Mariadb => (
                format!("{name}-0"),
                "mariadb",
                vec![
                    "bash",
                    "-c",
                    "MYSQL_PWD=\"$MARIADB_ROOT_PASSWORD\" exec mariadb -u root",
                ],
            ),
            Engine::Dragonfly => (
                format!("{name}-0"),
                "dragonfly",
                vec![
                    "sh",
                    "-c",
                    "REDISCLI_AUTH=\"$DFLY_requirepass\" exec redis-cli",
                ],
            ),
        };
        DatabaseShell {
            pod: self.primary.clone().unwrap_or(first),
            container: container.to_owned(),
            command: command.into_iter().map(str::to_owned).collect(),
        }
    }

    /// `mongosh` in a `MongoDBCommunity`'s member. No user's password is mounted there, so the
    /// person signs in with `db.auth()`. With TLS, the operator mounts its CA as the only file in
    /// `/var/lib/tls/ca/`; the member's certificate does not name localhost.
    fn community_shell(&self) -> Vec<String> {
        let port = self.connection.port;
        let options = self.connection.options.as_deref().unwrap_or_default();
        if options.split('&').any(|option| option == "tls=true") {
            let mongosh = format!(
                "exec mongosh --port {port} --tls --tlsCAFile /var/lib/tls/ca/*.pem \
                 --tlsAllowInvalidHostnames"
            );
            return vec!["bash".to_owned(), "-c".to_owned(), mongosh];
        }
        ["mongosh", "--port", &port.to_string()]
            .map(str::to_owned)
            .to_vec()
    }

    /// A row for `object`, which `provider` could not read because of `error`.
    ///
    /// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
    /// kind, so one that does not read is named.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
    )]
    pub fn unreadable(
        provider: &DatabaseProvider,
        namespace: &str,
        object: &DynamicObject,
        error: &crate::NotReadable,
    ) -> Self {
        let name = object.metadata.name.clone().unwrap_or_default();
        let read = &provider.clusters;
        Self {
            display_name: display_name(&object.metadata),
            provenance: zeabur_graph::provenance(&object.metadata),
            group: None,
            origin: zeabur_model::ObjectReference {
                uid: object.metadata.uid.clone(),
                ..zeabur_model::ObjectReference::complete(
                    &format!("{}/{}", read.group, read.version),
                    read.kind,
                    Some(namespace),
                    &name,
                )
            },
            engine: provider.engine,
            provider: provider.module.id.to_owned(),
            api_version: format!("{}/{}", read.group, read.version),
            api_group: read.group.to_owned(),
            api_group_version: read.version.to_owned(),
            kind: read.kind.to_owned(),
            resource: read.resource.to_owned(),
            state: State::Unknown,
            readiness: None,
            conditions: Vec::new(),
            phase: None,
            message: Some(error.to_string()),
            members: 0,
            ready: 0,
            primary: None,
            version: None,
            patch_version: None,
            automatic_updates: None,
            image: None,
            storage: None,
            storage_class: None,
            claims: Vec::new(),
            resources: None,
            connection: Connection {
                host: String::new(),
                port: 0,
                database: None,
                username: None,
                secret_name: String::new(),
                username_key: None,
                password_key: String::new(),
                options: None,
            },
            app: None,
            backups: Backups::default(),
            backup_abilities: None,
            shell: None,
            created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
            per_thread_caches: None,
            object: written(object),
            pods: Vec::new(),
            restored: None,
            unmanaged: provider.unmanaged,
            errors: vec![Status::invalid_field(
                &format!("{}/{}", read.group, read.version),
                read.kind,
                &name,
                "",
                &error.error,
            )],
            name,
        }
    }

    /// Why the object does not read at all, when it does not match its definition.
    #[must_use]
    pub fn unread(&self) -> Option<&Status> {
        self.errors.iter().find(|e| e.names_whole_object())
    }

    /// The database as a backup target.
    #[must_use]
    pub fn backup_target(&self) -> Target {
        Target {
            kind: TargetKind::Database,
            name: self.name.clone(),
            engine: Some(self.engine),
        }
    }

    /// Its schedules and backups, as the project's backups read them. A database that does not
    /// read, whose backup fields do not, or whose backup objects the person may not read
    /// (`refused`), comes with that failure as an unread input, so its state is unknown and not
    /// a guess from what is left.
    #[must_use]
    pub fn backup_findings(&self, refused: Option<&Status>) -> Findings {
        let why = self
            .unread()
            .or(refused)
            .into_iter()
            .chain(&self.backups.errors);
        Findings {
            schedules: self.backups.schedules.clone(),
            runs: self.backups.runs.clone(),
            restorable: Vec::new(),
            unclear: Vec::new(),
            unread: why
                .map(|error| Unread {
                    provider: self.provider.clone(),
                    targets: vec![self.backup_target()],
                    error: error.clone(),
                })
                .collect(),
        }
    }
}

/// `object` with the label of the database `database`.
pub fn labelled<K: Resource>(mut object: K, database: &str) -> K {
    object
        .meta_mut()
        .labels
        .get_or_insert_default()
        .insert(LABEL_DATABASE.to_owned(), database.to_owned());
    object
}

/// The name to show in place of an object's own, from its `metadata`.
pub(crate) fn display_name(metadata: &ObjectMeta) -> Option<String> {
    zeabur_model::display_name(metadata.annotations.as_ref(), &Conventions::ZEABUR)
}

/// The last managed write outside the operator's status updates.
pub(crate) fn last_write(metadata: &ObjectMeta) -> Option<Timestamp> {
    metadata
        .managed_fields
        .iter()
        .flatten()
        .filter(|entry| entry.subresource.is_none())
        .filter_map(|entry| entry.time.as_ref().map(|t| t.0))
        .max()
}

/// The backup an object in `state` was restored from, from Zeabur's annotations in its `metadata`.
pub(crate) fn restored(metadata: &ObjectMeta, state: State, copy: Outcome) -> Option<Restored> {
    let annotations = metadata.annotations.as_ref()?;
    Some(Restored {
        from: annotations.get(RESTORED_FROM)?.clone(),
        stage: match (state, copy) {
            (State::Failed, _) | (_, Outcome::Failed) => RestoreStage::Failed,
            (State::Progressing, _) | (_, Outcome::Running) => RestoreStage::Restoring,
            (State::Ready | State::Degraded, Outcome::Succeeded) => RestoreStage::Restored,
            _ => RestoreStage::Unknown,
        },
        failure: None,
        cause: None,
        unread: None,
        backup: annotations.get(RESTORED_BACKUP).cloned(),
        taken_at: annotations.get(RESTORED_TIME).and_then(|t| t.parse().ok()),
    })
}

/// The runs of the backup Jobs whose owner (a `CronJob` or the backup object) is named in
/// `owners`. The restore point is the time the Job finished. `place` reads where the backup went
/// from the command line of a container: the Job keeps it when the settings change.
pub(crate) fn job_runs(
    provider: &str,
    target: &Target,
    jobs: &[Job],
    owners: &[String],
    schedules: &mut [Schedule],
    place: impl Fn(&[&str]) -> Option<(Location, Option<Recorded>)>,
) -> Vec<Run> {
    jobs.iter()
        .filter_map(|job| {
            let owner = zeabur_graph::controller_of(&job.metadata)?;
            owners.contains(&owner.name).then_some((job, owner))
        })
        .map(|(job, owner)| {
            let status = job.status.as_ref();
            let finished = status.and_then(|s| s.completion_time.as_ref()).map(|t| t.0);
            let outcome = job_outcome(job);
            let failed = job_failure(job);
            let (location, recorded) = command_lines(job).find_map(|line| place(&line)).unzip();
            let run = Run {
                error: None,
                name: job.metadata.name.clone().unwrap_or_default(),
                provider: provider.to_owned(),
                targets: vec![target.clone()],
                outcome,
                started_at: crate::backups::started_at(
                    status.and_then(|s| s.start_time.as_ref()).map(|t| t.0),
                    &job.metadata,
                ),
                message: failed
                    .and_then(|c| c.message.clone().or_else(|| c.reason.clone()))
                    .filter(|m| !m.is_empty()),
                restore_from: finished
                    .filter(|_| outcome == Outcome::Succeeded)
                    .map(|t| t.to_string()),
                location,
                location_unknown: false,
                recorded: recorded.flatten(),
                finished_at: finished,
                object: None,
            };
            if owner.kind == "CronJob" {
                if target.engine == Some(Engine::Mysql) {
                    // MOCO has one policy. Its CronJob is named after the cluster.
                    if let [policy] = schedules {
                        record_start(policy, &run);
                    }
                } else {
                    record_run(schedules, Some(&owner.name), &run);
                }
            }
            run
        })
        .collect()
}

/// Record starts before limiting the history shown. Manual runs have no parent.
pub(crate) fn record_run(schedules: &mut [Schedule], name: Option<&str>, run: &Run) {
    let Some(name) = name else { return };
    if let Some(schedule) = schedules
        .iter_mut()
        .find(|s| s.name.rsplit('/').next() == Some(name) && s.targets == run.targets)
    {
        record_start(schedule, run);
    }
}

fn record_start(schedule: &mut Schedule, run: &Run) {
    if let Some(at) = run.time()
        && run.error.is_none()
        && schedule.created_at.is_none_or(|made| at >= made)
    {
        schedule.last_run = Some(at).max(schedule.last_run);
    }
}

/// The command and arguments of each container of a Job.
fn command_lines(job: &Job) -> impl Iterator<Item = Vec<&str>> {
    let pod = job.spec.as_ref().and_then(|s| s.template.spec.as_ref());
    pod.into_iter()
        .flat_map(|pod| pod.init_containers.iter().flatten().chain(&pod.containers))
        .map(|container| {
            let words = container.command.iter().chain(&container.args).flatten();
            words.map(String::as_str).collect()
        })
}

/// A completion time can remain after the conditions are gone.
pub(crate) fn job_outcome(job: &Job) -> Outcome {
    let reason = readiness::job(job).reason;
    if reason == Reason::JobFailed {
        Outcome::Failed
    } else if reason == Reason::JobComplete
        || job
            .status
            .as_ref()
            .is_some_and(|s| s.completion_time.is_some())
    {
        Outcome::Succeeded
    } else {
        Outcome::Running
    }
}

/// A restore Job can report a failure before the operator does.
pub(crate) fn restore_job(
    jobs: &[Job],
    name: &str,
    metadata: &ObjectMeta,
) -> (Outcome, Option<String>) {
    let Some(job) = jobs.iter().find(|job| {
        job.metadata.name.as_deref() == Some(name)
            && job
                .metadata
                .creation_timestamp
                .as_ref()
                .zip(metadata.creation_timestamp.as_ref())
                .is_none_or(|(job, database)| job.0 >= database.0)
    }) else {
        return (Outcome::Unknown, None);
    };
    let why = job_failure(job).map(|c| {
        let detail = c
            .message
            .as_deref()
            .filter(|m| !m.is_empty())
            .or(c.reason.as_deref())
            .unwrap_or("See its logs.");
        format!("The Job {name} could not restore the backup. {detail}")
    });
    (job_outcome(job), why)
}

fn job_failure(job: &Job) -> Option<&JobCondition> {
    job.status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|c| c.type_ == "Failed" && c.status == "True")
}

/// A quantity as written: a string, or an integer.
pub(crate) fn quantity(value: &IntOrString) -> Option<String> {
    match value {
        IntOrString::String(s) => Some(s.clone()).filter(|s| !s.is_empty()),
        IntOrString::Int(i) => Some(i.to_string()),
    }
}

/// `object` without `status` and `managedFields`.
///
/// Edge: the object of the provider's kind, as written, for edits.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the object of the provider's kind, as written, for edits"
)]
pub(crate) fn written(object: &DynamicObject) -> serde_json::Value {
    let mut value = serde_json::to_value(object).unwrap_or_default();
    if let Some(map) = value.as_object_mut() {
        map.remove("status");
        if let Some(metadata) = map
            .get_mut("metadata")
            .and_then(serde_json::Value::as_object_mut)
        {
            metadata.remove("managedFields");
        }
    }
    value
}

/// Serializes a [`State`] as its [`ServiceStatus`].
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's serialize_with passes a reference"
)]
pub(crate) fn serialize_status<S: serde::Serializer>(
    state: &State,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    state.status().serialize(serializer)
}

/// The state of a database from what members are ready, once the operator says it is serving.
pub(crate) const fn by_members(members: i64, ready: i64) -> State {
    if ready <= 0 {
        State::Failed
    } else if ready < members {
        State::Degraded
    } else {
        State::Ready
    }
}

/// Refuses a storage that does not parse, is zero, or is smaller than `current`.
///
/// # Errors
///
/// The sentence that says what the storage gets wrong.
pub fn check_storage(current: Option<&str>, next: &str) -> Result<(), String> {
    let wanted = bytes(next)
        .filter(|b| *b > 0)
        .ok_or_else(|| format!("{next:?} is not a storage size such as 10Gi."))?;
    match current.and_then(bytes) {
        Some(now) if wanted < now => Err(format!(
            "The storage cannot shrink from {} to {next}.",
            current.unwrap_or_default()
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_storage_only_grows() {
        assert!(check_storage(Some("10Gi"), "20Gi").is_ok());
        assert!(check_storage(None, "1Gi").is_ok());
        assert!(check_storage(Some("10Gi"), "5Gi").is_err());
        assert!(check_storage(Some("10Gi"), "0").is_err());
        assert!(check_storage(Some("10Gi"), "big").is_err());
    }

    #[test]
    fn an_image_tag_is_read_without_registry_ports_or_digests() {
        assert_eq!(
            tag("ghcr.io/cloudnative-pg/postgresql:18-standard-trixie"),
            Some("18-standard-trixie")
        );
        assert_eq!(tag("registry:5000/pg"), None);
        assert_eq!(tag("pg@sha256:abc"), None);
        assert_eq!(
            tag("registry:5000/mysql:8.4.13.1@sha256:abc"),
            Some("8.4.13.1")
        );
    }

    #[test]
    fn each_engine_has_one_provider_zeabur_manages() {
        let engines = [
            Engine::Postgresql,
            Engine::Mongodb,
            Engine::Mysql,
            Engine::Mariadb,
            Engine::Dragonfly,
        ];
        for engine in engines {
            let managed = PROVIDERS
                .iter()
                .filter(|p| p.engine == engine && !p.unmanaged);
            assert_eq!(managed.count(), 1, "{engine:?}");
        }
    }

    #[test]
    fn a_provider_is_found_by_the_group_of_its_object() {
        let found = DatabaseProvider::of("moco.cybozu.com/v1beta2", "MySQLCluster");
        assert_eq!(found.map(|p| p.module.id), Some("moco"));
        assert!(DatabaseProvider::of("moco.cybozu.com.example/v1", "MySQLCluster").is_none());
    }

    #[test]
    fn members_decide_the_state_of_a_serving_database() {
        assert_eq!(by_members(3, 3), State::Ready);
        assert_eq!(by_members(3, 2), State::Degraded);
        assert_eq!(by_members(1, 0), State::Failed);
    }
}
