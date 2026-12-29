//! Restoring a database into a new one, as a draft.
//!
//! `POST /projects/{p}/databases/{engine}/{name}/restore/plan` answers the changes that make a new
//! database from a backup of this one, or from a time of PostgreSQL or MySQL. The
//! server reads the database as the person and copies its object
//! ([`zeabur_modules::database_restore`]); the original does not change.
//!
//! The backup holds some passwords of the original (MongoDB's system users, MySQL's app user,
//! MariaDB's `root` and app user), so the new database gets Secrets of its own with the same
//! values. The draft names each Secret and its keys, and the apply reads the values as the person:
//! they never travel through the browser.
//!
//! `POST …/restore/again/plan`, on the new database, restores the same backup into it again after
//! its restore failed.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Deserialize;
use utoipa::ToSchema;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::backups::Location;
use zeabur_modules::database_restore::{KeptSecret, NoPoint, Point, copy};
use zeabur_modules::database_standing::standing;
use zeabur_modules::databases::Engine;
use zeabur_plan::{Change, Draft, SecretValues};

use super::database_changes::{find_with_backups, labelled, unread};
use super::volume_backups::{internal, missing, refused};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// What a new database starts from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DatabaseRestoreFrom {
    /// A finished backup.
    Backup {
        /// Its name, of the database's `backups.runs`.
        name: String,
    },
    /// A time, for a database whose `backups.standing.anyTime` holds.
    Time {
        /// A time up to `restorableTo`, from `anyTimeFrom` on when it is there, and outside the
        /// gap in the archive.
        #[schema(value_type = String, format = DateTime)]
        at: Timestamp,
    },
}

/// A new database from a backup of another.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseRestoreForm {
    /// What it starts from.
    pub from: DatabaseRestoreFrom,
    /// The new database's name.
    #[schema(value_type = crate::rules::DatabaseName)]
    pub name: String,
}

/// The changes that make a new database from a backup of this one, read as the person.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/restore/plan", tag = "projects",
    operation_id = "planDatabaseRestore",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql` or `mariadb`"),
           ("name" = String, Path, description = "The database")),
    request_body = DatabaseRestoreForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn restore(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
    Json(form): Json<DatabaseRestoreForm>,
) -> Result<Json<Draft>, ApiError> {
    let cluster = cluster.as_ref();
    let (database, backups_error) = find_with_backups(cluster, &project, engine, &name).await?;
    if let Some(status) = backups_error {
        return Err(unread(status));
    }
    let standing = standing(&database, None, (state.clock)());
    let point = match &form.from {
        DatabaseRestoreFrom::Backup { name } => Point::of_backup(&database, &standing, name),
        DatabaseRestoreFrom::Time { at } => Point::at(&database, &standing, *at),
    }
    .map_err(|e| match e {
        NoPoint::NoBackup(backup) => missing(
            &project,
            &format!("finished backup {backup} of database {name}"),
        ),
        NoPoint::Elsewhere(Location {
            destination,
            endpoint,
        }) => refused(format!(
            "This backup of database {name} is in {destination} at {}, and the database now keeps \
             its backups in another place. Set its backups to that place again, then restore it.",
            endpoint.as_deref().unwrap_or("the default endpoint")
        )),
        NoPoint::PlaceUnknown if engine == Engine::Postgresql => refused(format!(
            "The backup settings of database {name} changed after this backup, so it isn't known \
             whether the backup is still where they point. Once the next backup of the database \
             has finished, Zeabur OSS checks again."
        )),
        NoPoint::PlaceUnknown => refused(format!(
            "Nothing records where this backup of database {name} is stored, so Zeabur OSS can't \
             restore it."
        )),
        NoPoint::ArchiveGap(from) => {
            let (fix, key) = from.map_or_else(
                || {
                    (
                        "A new backup must finish before you can restore to a later time."
                            .to_owned(),
                        Message::new("database.restoreAfterBackup"),
                    )
                },
                |at| {
                    (
                        format!("After the gap, you can restore from {at} onward."),
                        Message::new("database.restoreFrom").with("at", at.to_string()),
                    )
                },
            );
            let mut problem = Problem::new(
                Kind::Invalid,
                format!("The database log may be incomplete. {fix}"),
            );
            problem.summary = Message::new("database.archiveGap");
            problem.fix = fix;
            problem.fix_key = Some(key);
            ApiError::from(problem)
        }
        NoPoint::OutsideRange(at) => {
            refused(format!("The backups of database {name} do not reach {at}."))
        }
    })?;
    let new = form.name.as_str();
    let made = copy(&database, &project, new, &point).map_err(|e| internal("new database", &e))?;
    let mut changes = Vec::new();
    for kept in &made.kept {
        changes.push(kept_secret(cluster, &project, new, kept).await?);
    }
    changes.extend(made.objects.into_iter().map(|object| Change::Create {
        object,
        yaml: None,
        generate: BTreeMap::new(),
        copy_from: None,
    }));
    Ok(Json(Draft::of(changes)))
}

/// The restore of the same backup into this database again, read as the person: only when every
/// restore into it failed. The operator of MongoDB makes the database first and restores into it,
/// so the database is there and may be empty.
#[utoipa::path(post, path = "/api/v1/projects/{project}/databases/{engine}/{name}/restore/again/plan", tag = "projects",
    operation_id = "planDatabaseRestoreAgain",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`mongodb`"),
           ("name" = String, Path, description = "The database the backup was restored into")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn again(
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
) -> Result<Json<Draft>, ApiError> {
    let (database, backups_error) =
        find_with_backups(cluster.as_ref(), &project, engine, &name).await?;
    if let Some(status) = backups_error {
        return Err(unread(status));
    }
    let failure = database
        .restored
        .and_then(|restored| restored.failure)
        .ok_or_else(|| {
            refused(format!(
                "Database {name} has no failed restore to try again, or another restore into it \
                 runs or has succeeded."
            ))
        })?;
    Ok(Json(Draft::of(vec![Change::Create {
        object: failure.again.ok_or_else(|| {
            let mut problem = Problem::new(
                Kind::Invalid,
                "Can't tell which backup this database was restored from.",
            );
            problem.summary = Message::new("databases.restoreSourceUnknown");
            problem.fix_for_occasion(
                "On the original database, choose a backup and restore it into a new database.",
                Message::new("databases.restoreSourceUnknown.fix"),
            );
            ApiError::from(problem)
        })?,
        yaml: None,
        generate: BTreeMap::new(),
        copy_from: None,
    }])))
}

/// The copy of the Secret `kept` names, for the database `database`.
///
/// # Errors
///
/// When the person may not read the original's Secret, or it is gone: the new database could not
/// start without the passwords the backup holds.
async fn kept_secret(
    cluster: &dyn Cluster,
    project: &str,
    database: &str,
    kept: &KeptSecret,
) -> Result<Change, ApiError> {
    let from = kept.from.as_str();
    let values = cluster.reveal_secret(project, from).await.map_err(|e| {
        read_problem(
            e,
            &format!("Secret {from}"),
            get_read("", "secrets", Some(project), from),
        )
    })?;
    Ok(Change::Create {
        object: empty_secret(database, kept.into.clone())?,
        yaml: None,
        generate: BTreeMap::new(),
        copy_from: Some(SecretValues {
            secret: from.to_owned(),
            keys: values.into_keys().collect(),
        }),
    })
}

/// A Secret `name` of the database `database`, whose values the apply fills in.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn empty_secret(database: &str, name: String) -> Result<serde_json::Value, ApiError> {
    let secret = Secret {
        metadata: ObjectMeta {
            name: Some(name),
            ..ObjectMeta::default()
        },
        type_: Some("Opaque".to_owned()),
        ..Secret::default()
    };
    serde_json::to_value(labelled(secret, database)).map_err(|e| internal("Secret", &e))
}
