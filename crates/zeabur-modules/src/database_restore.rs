//! Restoring a backup of a database into a new one.
//!
//! The new database copies the original's object and starts from the backup; the original does not
//! change. The `zeabur.com/restored-*` annotations tie the two together. Each engine's part of the
//! spec is in its own module's `writes`.

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::ServiceAccount;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use zeabur_model::kernel::names::LABEL_DATABASE;

use crate::backups::{Location, Outcome, Recorded};
use crate::database_standing::Standing;
use crate::databases::{
    Database, DatabaseProvider, Engine, RESTORED_BACKUP, RESTORED_FROM, RESTORED_TIME,
};
use crate::merge_patch::Json;
use crate::moco::{self, APP_DATABASE, APP_SECRET};

/// A backup in its bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBackup {
    /// What its operator restores ([`crate::backups::Run::restore_from`]).
    pub from: String,
    /// Where it is.
    pub place: Location,
    /// What else its place needs.
    pub recorded: Option<Recorded>,
}

/// What a copy starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// A backup.
    Backup(StoredBackup),
    /// A time in the archived log of PostgreSQL.
    Time(Timestamp),
}

/// The point of a database a copy starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    /// The backup's name, or the time.
    pub name: String,
    /// The time its data is from, when known.
    pub taken_at: Option<Timestamp>,
    /// What the copy starts from.
    pub start: Start,
}

/// Why a database cannot be restored to a point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoPoint {
    /// It has no finished backup of this name.
    NoBackup(String),
    /// The backup is not where the database keeps its backups now, and its operator restores from
    /// there only.
    Elsewhere(Location),
    /// Nothing says where the backup is.
    PlaceUnknown,
    /// The database's backup settings changed after the backup, so it may be elsewhere. The next
    /// finished backup tells.
    PlaceChanged,
    /// The archive may be incomplete until the next base backup finishes.
    ArchiveGap(Option<Timestamp>),
    /// Its operator does not restore to this time.
    OutsideRange(Timestamp),
}

impl Point {
    /// The point of the backup `name` of `database`, whose backups stand as `standing`.
    ///
    /// # Errors
    ///
    /// When no backup of this name can be restored.
    pub fn of_backup(
        database: &Database,
        standing: &Standing,
        name: &str,
    ) -> Result<Self, NoPoint> {
        let missing = || NoPoint::NoBackup(name.to_owned());
        let run = database
            .backups
            .runs
            .iter()
            .find(|run| run.outcome == Outcome::Succeeded && run.name == name)
            .ok_or_else(missing)?;
        match (&run.restore_from, &run.location) {
            (Some(from), Some(place)) if standing.restorable_to.is_some() => Ok(Self {
                name: name.to_owned(),
                taken_at: run.started_at,
                start: Start::Backup(StoredBackup {
                    from: from.clone(),
                    place: place.clone(),
                    recorded: run.recorded.clone(),
                }),
            }),
            (None, Some(location)) => Err(NoPoint::Elsewhere(location.clone())),
            (None, None) if run.location_unknown => {
                Err(if database.id.engine == Engine::Postgresql {
                    NoPoint::PlaceChanged
                } else {
                    NoPoint::PlaceUnknown
                })
            }
            _ => Err(missing()),
        }
    }

    /// The point `time`, to the second, of `database`, whose backups stand as `standing`.
    ///
    /// # Errors
    ///
    /// When the times it can be restored to do not include `time`.
    pub fn at(database: &Database, standing: &Standing, time: Timestamp) -> Result<Self, NoPoint> {
        let outside = || NoPoint::OutsideRange(time);
        let second = Timestamp::from_second(time.as_second())
            .ok()
            .ok_or_else(outside)?;
        if let Some(gap) = standing.archive_break
            && standing.before_break_to.is_none_or(|end| time > end)
            && gap.complete_from.is_none_or(|start| second < start)
        {
            return Err(NoPoint::ArchiveGap(gap.complete_from));
        }
        let to = standing
            .restorable_to
            .filter(|_| standing.any_time)
            .ok_or_else(outside)?;
        if standing.any_time_from.is_some_and(|from| second < from) || time > to {
            return Err(outside());
        }
        let start = if database.id.engine == Engine::Mysql {
            // MOCO looks for the backup before the time itself, in one bucket.
            Start::Backup(StoredBackup {
                from: second.to_string(),
                place: moco::place_at(&database.backups, second).ok_or_else(outside)?,
                recorded: None,
            })
        } else {
            Start::Time(second)
        };
        Ok(Self {
            name: second.to_string(),
            taken_at: Some(second),
            start,
        })
    }
}

/// A Secret of the original whose values the copy gets in a Secret of its own.
///
/// The backup holds these passwords. With its own Secret the copy still starts after the original
/// and its Secrets are deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptSecret {
    /// The original's.
    pub from: String,
    /// The copy's.
    pub into: String,
}

/// What makes the copy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copy {
    /// The objects to create, in order.
    pub objects: Vec<Json>,
    /// The Secrets whose values the copy keeps.
    pub kept: Vec<KeptSecret>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct New<'a, T> {
    api_version: &'a str,
    kind: &'a str,
    metadata: ObjectMeta,
    spec: T,
}

#[derive(Default, Deserialize)]
struct Written {
    #[serde(default)]
    metadata: ObjectMeta,
}

/// `name`'s metadata: the original's finalizers and app user, and where it came from.
fn metadata(source: &Database, name: &str, point: &Point) -> Result<ObjectMeta, serde_json::Error> {
    let original = Written::deserialize(&source.object)?.metadata;
    let mut annotations: BTreeMap<String, String> = original
        .annotations
        .unwrap_or_default()
        .into_iter()
        .filter(|(key, _)| key == APP_DATABASE || key == APP_SECRET)
        .collect();
    annotations.insert(RESTORED_FROM.to_owned(), source.id.name.clone());
    annotations.insert(RESTORED_BACKUP.to_owned(), point.name.clone());
    annotations.extend(
        point
            .taken_at
            .map(|time| (RESTORED_TIME.to_owned(), time.to_string())),
    );
    Ok(ObjectMeta {
        name: Some(name.to_owned()),
        finalizers: original.finalizers,
        annotations: Some(annotations),
        labels: Some(made_for(name)),
        ..ObjectMeta::default()
    })
}

/// The label of the objects of the database `name`.
pub(crate) fn made_for(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(LABEL_DATABASE.to_owned(), name.to_owned())])
}

/// The ServiceAccount `name` of `database`.
pub(crate) fn account(database: &str, name: String, mounts_token: Option<bool>) -> ServiceAccount {
    ServiceAccount {
        metadata: ObjectMeta {
            name: Some(name),
            labels: Some(made_for(database)),
            ..ObjectMeta::default()
        },
        automount_service_account_token: mounts_token,
        ..ServiceAccount::default()
    }
}

/// The ServiceAccount of its own that the copy `name` of `source` needs, which the `runners` then
/// name.
///
/// A database made from the catalogue owns the account `<name>-workload` of its Pods, so the copy
/// has one of its own, to outlive the original. None when the Pods run as another account, which
/// stays.
pub(crate) fn own_account<'a>(
    source: &str,
    name: &str,
    runners: impl Iterator<Item = &'a mut Option<String>>,
) -> Option<ServiceAccount> {
    let theirs = format!("{source}-workload");
    let own = format!("{name}-workload");
    let mut owned = false;
    for runner in runners.filter(|r| r.as_ref() == Some(&theirs)) {
        *runner = Some(own.clone());
        owned = true;
    }
    owned.then(|| account(name, own, Some(false)))
}

/// The copy of a database in this namespace, with this name and metadata, that starts from there.
/// Empty when the operator does not start one from it.
pub type Restore = fn(&Database, &str, &str, ObjectMeta, &Start) -> Result<Copy, serde_json::Error>;

/// The objects that make the database `name` in `namespace` from `point` of `source`.
///
/// # Errors
///
/// When the original's object does not read, or a copy does not serialize.
pub fn copy(
    source: &Database,
    namespace: &str,
    name: &str,
    point: &Point,
) -> Result<Copy, serde_json::Error> {
    let metadata = metadata(source, name, point)?;
    let restore = DatabaseProvider::managed(source.id.engine).and_then(|p| p.restore);
    restore.map_or_else(
        || Ok(Copy::default()),
        |restore| restore(source, namespace, name, metadata, &point.start),
    )
}

/// The copy of `source` with `metadata` and `spec`.
pub(crate) fn database(
    source: &Database,
    metadata: ObjectMeta,
    spec: &impl Serialize,
) -> Result<Json, serde_json::Error> {
    serde_json::to_value(New {
        api_version: &source.id.api_version,
        kind: &source.id.kind,
        metadata,
        spec,
    })
}
