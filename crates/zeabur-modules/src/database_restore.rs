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

use crate::backups::{Location, Outcome};
use crate::database_standing::Standing;
use crate::databases::{Database, Engine, RESTORED_BACKUP, RESTORED_FROM, RESTORED_TIME};
use crate::merge_patch::{Json, spec_of};
use crate::moco::{APP_DATABASE, APP_SECRET};
use crate::{cloudnative_pg, mariadb_operator, moco, percona_mongodb};

/// What a copy starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// A backup, as its operator names what to restore ([`crate::backups::Run::restore_from`]).
    Backup(String),
    /// A time, for an engine that archives its log.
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
    /// The backup is not where the database keeps its backups now.
    Elsewhere(Location),
    /// Nothing says where the backup is.
    LocationUnknown,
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
        match &run.restore_from {
            Some(from) if standing.restorable_to.is_some() => Ok(Self {
                name: name.to_owned(),
                taken_at: run.started_at,
                start: Start::Backup(from.clone()),
            }),
            None if database.engine == Engine::Postgresql => Err(run
                .location
                .clone()
                .map_or(NoPoint::LocationUnknown, NoPoint::Elsewhere)),
            _ => Err(missing()),
        }
    }

    /// The point `time`, to the second, of a database whose backups stand as `standing`.
    ///
    /// # Errors
    ///
    /// When the times it can be restored to do not include `time`.
    pub fn at(standing: &Standing, time: Timestamp) -> Result<Self, NoPoint> {
        let outside = || NoPoint::OutsideRange(time);
        let (from, to) = standing
            .any_time_from
            .zip(standing.restorable_to)
            .ok_or_else(outside)?;
        if !(from..=to).contains(&time) {
            return Err(outside());
        }
        let time = Timestamp::from_second(time.as_second())
            .ok()
            .ok_or_else(outside)?;
        Ok(Self {
            name: time.to_string(),
            taken_at: Some(time),
            start: Start::Time(time),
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
    /// The Secret whose values the copy keeps.
    pub kept: Option<KeptSecret>,
    /// The name of a Secret to create with a new password under `password`.
    pub password: Option<String>,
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
    annotations.insert(RESTORED_FROM.to_owned(), source.name.clone());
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

fn made_for(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(LABEL_DATABASE.to_owned(), name.to_owned())])
}

fn account(database: &str, name: String, mounts_token: Option<bool>) -> ServiceAccount {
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
fn own_account<'a>(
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
    let from = match &point.start {
        Start::Backup(from) => from.clone(),
        Start::Time(time) => time.to_string(),
    };
    match source.engine {
        Engine::Postgresql => {
            let mut spec = spec_of(&source.object)?;
            cloudnative_pg::writes::restore(&mut spec, source, &point.start)?;
            Ok(Copy {
                objects: vec![database(source, metadata, &spec)?],
                ..Copy::default()
            })
        }
        Engine::Mongodb => mongodb(source, name, metadata, &from),
        Engine::Mysql => mysql(source, namespace, name, metadata, &from),
        Engine::Mariadb => mariadb(source, name, metadata, &from),
        // Zeabur does not back Dragonfly up, so it has no point to start from.
        Engine::Dragonfly => Ok(Copy::default()),
    }
}

fn database(
    source: &Database,
    metadata: ObjectMeta,
    spec: &impl Serialize,
) -> Result<Json, serde_json::Error> {
    serde_json::to_value(New {
        api_version: &source.api_version,
        kind: &source.kind,
        metadata,
        spec,
    })
}

fn mongodb(
    source: &Database,
    name: &str,
    metadata: ObjectMeta,
    destination: &str,
) -> Result<Copy, serde_json::Error> {
    let mut spec: percona_mongodb::writes::ClusterEdit = spec_of(&source.object)?;
    let runners = spec.replsets.iter_mut().flatten();
    let own = own_account(
        &source.name,
        name,
        runners.map(|r| &mut r.service_account_name),
    );
    let users = KeptSecret {
        from: source.connection.secret_name.clone(),
        into: format!("{name}-secrets"),
    };
    let store = source.backups.store.as_ref().map(|s| s.name.as_str());
    let mut restore = percona_mongodb::writes::restore(
        &mut spec,
        name,
        users.into.clone(),
        source.version.as_deref(),
        store,
        destination,
    )?;
    restore.metadata.labels = Some(made_for(name));
    let mut objects: Vec<Json> = own
        .map(serde_json::to_value)
        .transpose()?
        .into_iter()
        .collect();
    objects.push(database(source, metadata, &spec)?);
    objects.push(serde_json::to_value(restore)?);
    Ok(Copy {
        objects,
        kept: Some(users),
        password: None,
    })
}

fn mysql(
    source: &Database,
    namespace: &str,
    name: &str,
    mut metadata: ObjectMeta,
    taken: &str,
) -> Result<Copy, serde_json::Error> {
    let mut spec = spec_of(&source.object)?;
    let job = format!("{name}-restore");
    moco::writes::restore(&mut spec, source, namespace, job.clone(), taken)?;
    let app = metadata
        .annotations
        .as_mut()
        .and_then(|annotations| annotations.get_mut(APP_SECRET))
        .map(|secret| {
            let into = format!("{name}-app");
            KeptSecret {
                from: std::mem::replace(secret, into.clone()),
                into,
            }
        });
    Ok(Copy {
        objects: vec![
            // MOCO binds the Job's account to a Role of its own and the Job reads the cluster
            // through it, so its token stays mounted.
            serde_json::to_value(account(name, job, None))?,
            database(source, metadata, &spec)?,
        ],
        kept: app,
        password: None,
    })
}

fn mariadb(
    source: &Database,
    name: &str,
    metadata: ObjectMeta,
    taken: &str,
) -> Result<Copy, serde_json::Error> {
    let mut spec: mariadb_operator::writes::ClusterEdit = spec_of(&source.object)?;
    let runner = std::iter::once(&mut spec.service_account_name);
    let own = own_account(&source.name, name, runner);
    let root = format!("{name}-root");
    let app = format!("{name}-app");
    let kept = spec
        .root_password_secret_key_ref
        .as_ref()
        .and_then(|password| password.name.clone())
        .map(|from| KeptSecret {
            from,
            into: root.clone(),
        });
    let store = source.backups.store.as_ref();
    mariadb_operator::writes::restore(
        &mut spec,
        (root, app.clone()),
        store.map_or_default(|s| s.name.as_str()),
        taken,
    )?;
    let mut objects: Vec<Json> = own
        .map(serde_json::to_value)
        .transpose()?
        .into_iter()
        .collect();
    objects.push(database(source, metadata, &spec)?);
    Ok(Copy {
        objects,
        kept,
        password: spec.password_secret_key_ref.is_some().then_some(app),
    })
}
