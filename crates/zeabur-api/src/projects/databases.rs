//! The databases capability in the API: a project's databases in its document
//! (`GET /projects/{p}`), and with their backups and restores (`GET /projects/{p}/databases`).
//!
//! The document needs only the operators' own objects (`list`), read beside its other kinds; the
//! pods and claims come from the document's read. An operator's API that fails, or does not answer
//! within `WITHIN`, is named in `errors`, so it does not keep the services back.
//!
//! `GET /projects/{p}/databases` lists the database clusters an operator runs in the project
//! (CloudNativePG for PostgreSQL, the Percona Operator for MongoDB and MongoDB Controllers for
//! Kubernetes for MongoDB, MOCO for MySQL, mariadb-operator for MariaDB, the Dragonfly Operator for
//! Dragonfly; see `zeabur_modules::databases`), with their state, where to connect and their
//! backups. Zeabur does not create the databases of MongoDB Controllers for Kubernetes and edits
//! only their YAML.
//!
//! Each provider is data (`zeabur_modules::databases::PROVIDERS`): its database objects, and the
//! other objects its databases are read with (backups, backup policies, the Jobs MOCO and
//! mariadb-operator take each backup in). Those are read once each, and only when one of the
//! provider's databases is there.
//!
//! Each operator's objects are read as the person, in the project's namespace. An operator whose
//! API is not served is "not installed"; a refused read is named in `unreadable` and its engine
//! is "refused". A refused or missing read of what the databases are read with leaves them
//! without it, and the operator's `backups` says so. The rest of the answer stands either way. No
//! Secret is read: the connection details come from the objects, and the interface reveals the
//! password, as the person, only when asked (`POST /projects/{p}/secrets/{name}/reveal`).
//!
//! Each database carries the pods and claims it owns (`members.rs`), which its logs, events and
//! terminal are read from; a refused read leaves them empty.
//!
//! Databases are created, changed and backed up through plans like any other change, and the
//! writes go with the person's credential.

use std::time::Duration;

use axum::extract::State;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::Snapshot;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, DynamicObject, ListRequest, LogOptions, ResourceRef};
use zeabur_model::readiness::Condition;
use zeabur_model::{PodSummary, Reader};
use zeabur_modules::database_backups::Current;
use zeabur_modules::database_standing::{Abilities, Standing, standing};
use zeabur_modules::databases::{
    Backups, Database, DatabaseProvider, DatabaseShell, Details, Engine, Identity, Objects,
    Overview, PROVIDERS, RestoreStage,
};
use zeabur_modules::{Read, databases, mariadb_operator, moco, percona_mongodb};

use crate::cluster::catalog;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::backups::read_all;
use crate::projects::members::Members;

/// Whether an engine's operator, and its backup component, could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseOperator {
    /// The engine.
    pub engine: Engine,
    /// The operator's module (`cloudnative-pg`).
    pub module: String,
    /// Why its objects could not be read: `404 NotFound` when its API is not served, the refusal
    /// when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Why what its databases' backups are read from could not be read: the Barman Cloud
    /// plugin's `ObjectStore`s and the operator's backups for PostgreSQL, the backup objects and
    /// Jobs for the others. With no database here, nothing is read and it is `error`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backups_error: Option<Status>,
    /// The catalogue component that installs the operator.
    pub component: Option<zeabur_catalog::ComponentRef>,
    /// Zeabur shows its databases and edits their YAML, but does not create, delete, back up,
    /// restore or export them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmanaged: bool,
    /// Zeabur can restart its databases.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
}

/// A project's databases, with their backups and restores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDatabases {
    /// One per operator this build knows.
    pub operators: Vec<DatabaseOperator>,
    /// The databases, by engine, then name.
    pub items: Vec<DatabaseAnswer>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// How long the project document waits for an operator's databases.
pub(crate) const WITHIN: Duration = Duration::from_secs(3);

/// What belongs to a database: its pods and claims, and where its terminal opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseMembers {
    /// The PersistentVolumeClaims it owns, by name, along owner references; empty when they cannot
    /// be read.
    pub claims: Vec<String>,
    /// The pods it owns, by name, along owner references; empty when they cannot be read.
    pub pods: Vec<PodSummary>,
    /// Where a terminal opens in it, and what runs there.
    #[schema(value_type = Option<DatabaseShell>)]
    pub shell: DatabaseShell,
}

/// A database in the project document.
///
/// It has what the pages that list it, connect a service to it or open a terminal in it need.
/// `GET /projects/{project}/databases` adds its backups, its restore and its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseSummary {
    /// Which object it is.
    #[serde(flatten)]
    pub id: Identity,
    /// What its operator says.
    #[serde(flatten)]
    pub overview: Overview,
    /// What belongs to it.
    #[serde(flatten)]
    pub members: DatabaseMembers,
    /// The services that use it, whichever tool manages them. The project's `errors` name the
    /// kinds of workload that could not be read, so some of them can be missing.
    pub readers: Vec<Reader>,
}

/// One database cluster, with its backups, its restore and its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Database)]
pub struct DatabaseAnswer {
    /// Which object it is.
    #[serde(flatten)]
    pub id: Identity,
    /// What its operator says, as in the project document.
    #[serde(flatten)]
    pub overview: Overview,
    /// What its operator says besides.
    #[serde(flatten)]
    pub details: Details,
    /// What belongs to it.
    #[serde(flatten)]
    pub members: DatabaseMembers,
    /// Its `status.conditions`, as the operator writes them.
    pub conditions: Vec<Condition>,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// A newer patch release of this line available from the catalog, on request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch_version: Option<String>,
    /// Its backups.
    pub backups: DatabaseBackups,
    /// What Zeabur can do with its backups; absent when it does not back the database up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_abilities: Option<Abilities>,
}

/// A database's backups, and how they stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseBackups {
    /// What its objects say.
    #[serde(flatten)]
    pub read: Backups,
    /// Where and when they go; absent while there is no store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<Current>,
    /// How they stand.
    pub standing: Standing,
}

/// The databases in a project document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseList {
    /// One per operator this build knows. `backupsError` says nothing here: no backup is read.
    pub operators: Vec<DatabaseOperator>,
    /// The databases, by engine, then name.
    pub items: Vec<DatabaseSummary>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

impl DatabaseList {
    /// `found`, with the pods and claims among `snapshot`'s that each database owns.
    pub(crate) fn new(found: Found, snapshot: &Snapshot) -> Self {
        let Found {
            operators,
            items,
            errors,
            ..
        } = found;
        let items = if items.is_empty() {
            Vec::new()
        } else {
            with_members(items, &Members::of_project(snapshot))
        };
        Self {
            operators,
            items: items
                .into_iter()
                .map(|(database, members)| DatabaseSummary {
                    id: database.id,
                    overview: database.overview,
                    members,
                    readers: Vec::new(),
                })
                .collect(),
            errors,
        }
    }
}

/// The databases of a project with their backups and restores, read as the person, from every
/// database operator this build knows (CloudNativePG, the Percona Operator for MongoDB, MongoDB
/// Controllers for Kubernetes, MOCO, mariadb-operator, the Dragonfly Operator).
#[utoipa::path(get, path = "/api/v1/projects/{project}/databases", tag = "projects",
    operation_id = "getProjectDatabases",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectDatabases), Problems<403>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectDatabases>, ApiError> {
    let catalog = catalog::current(&state).await;
    read(cluster.as_ref(), &catalog, &project, (state.clock)())
        .await
        .map(Json)
}

pub(crate) async fn read(
    cluster: &dyn Cluster,
    catalog: &catalog::Current,
    project: &str,
    now: Timestamp,
) -> Result<ProjectDatabases, ApiError> {
    let failed = |e: zeabur_kube::ClusterError| {
        ApiError::from(e.into_problem(&format!("databases of {project}")))
    };
    let Found {
        operators,
        mut items,
        errors,
        ..
    } = read_found(cluster, &catalog.components, project, |_| true)
        .await
        .map_err(failed)?;
    check_maria_restores(cluster, project, &mut items).await;
    let items = if items.is_empty() {
        Vec::new()
    } else {
        let members = Members::read(cluster, project, now).await.map_err(failed)?;
        let mut items = with_members(items, &members);
        explain_mysql_restores(cluster, project, &mut items, &members).await;
        items
    };
    let answer = |(database, members): (Database, DatabaseMembers)| {
        let id = &database.id;
        let patch = catalog.database_patches.get(&id.engine);
        let patch = patch.filter(|patch| !id.unmanaged && patch.updates(&database));
        DatabaseAnswer {
            patch_version: patch.map(|patch| patch.version.clone()),
            backup_abilities: Abilities::of(id.engine).filter(|_| !id.unmanaged),
            backups: DatabaseBackups {
                current: Current::of(&database),
                standing: standing_of(&database, &operators, now),
                read: database.backups,
            },
            id: database.id,
            overview: database.overview,
            details: database.details,
            members,
            conditions: database.conditions,
            created_at: database.created_at,
        }
    };
    Ok(ProjectDatabases {
        items: items.into_iter().map(answer).collect(),
        operators,
        errors,
    })
}

/// How the backups of `database` stand. `operators` are those it was read from.
pub(crate) fn standing_of(
    database: &Database,
    operators: &[DatabaseOperator],
    now: Timestamp,
) -> Standing {
    let unread = operators
        .iter()
        .find(|o| o.module == database.id.provider)
        .and_then(|o| o.backups_error.as_ref());
    standing(database, unread, now)
}

/// Reads why each failed MySQL restore failed: only the log of its Job says.
async fn explain_mysql_restores(
    cluster: &dyn Cluster,
    project: &str,
    items: &mut [(Database, DatabaseMembers)],
    members: &Members<'_>,
) {
    let failed = items.iter_mut().filter(|(db, _)| {
        db.id.engine == Engine::Mysql
            && db
                .details
                .restored
                .as_ref()
                .is_some_and(|restored| restored.stage == RestoreStage::Failed)
    });
    join_all(failed.map(|(copy, own)| async move {
        let job = moco::restore_job(&copy.id.name);
        let Some(pod) = own.pods.iter().find(|pod| {
            members
                .pod(&pod.name)
                .and_then(|pod| pod.metadata.labels.as_ref())
                .and_then(|labels| labels.get("batch.kubernetes.io/job-name"))
                .is_some_and(|name| *name == job)
        }) else {
            return;
        };
        let options = LogOptions {
            tail_lines: Some(20),
            limit_bytes: Some(16 * 1024),
            ..LogOptions::default()
        };
        // Without the log the copy keeps the Job's own reason.
        if let Ok(log) = cluster.pod_logs(project, &pod.name, &options).await {
            moco::explain_restore(copy, &log);
        }
    }))
    .await;
}

async fn check_maria_restores(cluster: &dyn Cluster, project: &str, items: &mut [Database]) {
    let copies: Vec<_> = items
        .iter_mut()
        .filter(|db| mariadb_operator::needs_restore_events(db))
        .collect();
    if !copies.is_empty() {
        let events = ResourceRef::of::<Event>();
        let request =
            ListRequest::new(&events, Some(project)).fields(mariadb_operator::RESTORE_FAILURES);
        let read = cluster.list_page(&request).await;
        match read.and_then(|list| list.typed::<Event>()) {
            Ok(events) => {
                for copy in copies {
                    mariadb_operator::check_restore(copy, &events);
                }
            }
            Err(error) => {
                let status = crate::views::status_of(error);
                for copy in copies
                    .into_iter()
                    .filter_map(|db| db.details.restored.as_mut())
                {
                    copy.unread.get_or_insert_with(|| status.clone());
                }
            }
        }
    }
}

/// What the providers' objects say about the databases, before their pods and claims.
pub(crate) struct Found {
    pub operators: Vec<DatabaseOperator>,
    pub items: Vec<Database>,
    /// When a person or a tool last changed one of them.
    pub changed_at: Option<Timestamp>,
    pub errors: Vec<Status>,
}

/// The databases of the providers `wanted` names, read as the person. The providers are read
/// together; then what their databases are read with, once each, and only when one of the
/// provider's databases is there.
pub(crate) async fn read_found(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    wanted: impl Fn(&DatabaseProvider) -> bool,
) -> Result<Found, zeabur_kube::ClusterError> {
    let mut unreadable = Vec::new();
    let providers: Vec<&DatabaseProvider> = PROVIDERS.iter().filter(|p| wanted(p)).collect();
    let reads = join_all(
        providers
            .iter()
            .map(|provider| read_one(cluster, &provider.clusters, project)),
    )
    .await;
    let mut listed = Vec::new();
    for (provider, read) in providers.into_iter().zip(reads) {
        let (clusters, refused) = read?;
        unreadable.extend(refused);
        listed.push((provider, clusters));
    }
    let mut needed: Vec<&Read> = Vec::new();
    for read in listed
        .iter()
        .filter(|(_, clusters)| clusters.as_ref().is_ok_and(|c| !c.is_empty()))
        .flat_map(|(provider, _)| provider.with)
    {
        if !needed.contains(&read) {
            needed.push(read);
        }
    }
    let reads = join_all(needed.iter().map(|read| read_one(cluster, read, project))).await;
    let mut with = Objects::default();
    let mut with_errors: Vec<(Read, Option<Status>)> = Vec::new();
    for (read, result) in needed.into_iter().zip(reads) {
        let (objects, refused) = result?;
        unreadable.extend(refused);
        let error = match objects {
            Ok(objects) => {
                with.insert(*read, objects);
                None
            }
            Err(error) => Some(error),
        };
        with_errors.push((*read, error));
    }
    Ok(found(
        catalogue,
        project,
        listed,
        &with,
        &with_errors,
        unreadable,
    ))
}

/// Each operator's database objects, or why there are none.
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
pub(crate) struct Listed {
    clusters: Vec<(
        &'static DatabaseProvider,
        Result<Vec<DynamicObject>, Status>,
    )>,
    errors: Vec<Status>,
}

impl Listed {
    /// The databases without their backups. `jobs` are the project's: a Job sets up or restores
    /// some databases, and says so before their operator does.
    pub(crate) fn found(
        self,
        catalogue: &[zeabur_catalog::Component],
        project: &str,
        jobs: &[Job],
    ) -> Found {
        let mut with = Objects::default();
        if self.clusters.iter().any(|(provider, clusters)| {
            provider.with.contains(&databases::JOBS)
                && clusters.as_ref().is_ok_and(|c| !c.is_empty())
        }) {
            let jobs = jobs
                .iter()
                .filter_map(|job| serde_json::from_value(serde_json::to_value(job).ok()?).ok())
                .collect();
            with.insert(databases::JOBS, jobs);
        }
        found(catalogue, project, self.clusters, &with, &[], self.errors)
    }
}

/// What an operator whose `read` took longer than [`WITHIN`] says.
pub(crate) fn late(read: &Read) -> Status {
    Status::from_code(
        504,
        format!(
            "{} did not answer within {} seconds.",
            read.group,
            WITHIN.as_secs()
        ),
    )
}

/// The database objects of every operator, read as the person. A read that fails or takes longer
/// than [`WITHIN`] is an error of its operator.
pub(crate) async fn list(cluster: &dyn Cluster, project: &str) -> Listed {
    let reads = join_all(PROVIDERS.iter().map(|provider| async move {
        let read = &provider.clusters;
        let failed = |status| {
            let request = read.resource().listed_in(Some(project));
            let status = crate::views::refused(request, status);
            (Err(status.clone()), vec![status])
        };
        let answer = tokio::time::timeout(WITHIN, read_one(cluster, read, project)).await;
        let (clusters, errors) = match answer {
            Ok(Ok(read)) => read,
            Ok(Err(error)) => failed(crate::views::status_of(error)),
            Err(_elapsed) => failed(late(read)),
        };
        ((provider, clusters), errors)
    }))
    .await;
    let (clusters, errors): (Vec<_>, Vec<_>) = reads.into_iter().unzip();
    Listed {
        clusters,
        errors: errors.into_iter().flatten().collect(),
    }
}

/// What `listed`, each operator's objects or why there are none, and the objects read `with` them
/// say about the databases.
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
fn found(
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    listed: Vec<(&DatabaseProvider, Result<Vec<DynamicObject>, Status>)>,
    with: &Objects,
    with_errors: &[(Read, Option<Status>)],
    errors: Vec<Status>,
) -> Found {
    let changed_at = listed
        .iter()
        .flat_map(|(_, clusters)| clusters.iter().flatten())
        .filter_map(|c| zeabur_timeline::last_change(&c.metadata))
        .max();
    let mut items = Vec::new();
    let mut operators = Vec::new();
    for (provider, clusters) in listed {
        let (error, backups_error) = match clusters {
            Ok(clusters) => {
                items.extend(clusters.iter().map(|c| {
                    let mut database = provider.database(project, c, with);
                    if let Some(copy) = &mut database.details.restored
                        && copy.stage == RestoreStage::Unknown
                    {
                        copy.unread = with_errors
                            .iter()
                            .filter(|(read, _)| {
                                provider.with.contains(read)
                                    && (*read == databases::JOBS
                                        || *read == percona_mongodb::RESTORES)
                            })
                            .find_map(|(_, error)| error.clone());
                    }
                    database
                }));
                let backups_error = with_errors
                    .iter()
                    .filter(|(read, _)| provider.with.contains(read))
                    .find_map(|(_, error)| error.clone());
                (None, backups_error)
            }
            Err(error) => (Some(error.clone()), Some(error)),
        };
        operators.push(DatabaseOperator {
            engine: provider.engine,
            module: provider.module.id.to_owned(),
            error,
            backups_error,
            component: crate::cluster::modules::component(catalogue, provider.module),
            unmanaged: provider.unmanaged,
            restart: provider.restart,
        });
    }
    Found {
        operators,
        items,
        changed_at,
        errors,
    }
}

/// The objects `read` lists in `project`, or why not, with the read it was refused.
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
pub(crate) async fn read_one(
    cluster: &dyn Cluster,
    read: &Read,
    project: &str,
) -> Result<(Result<Vec<DynamicObject>, Status>, Vec<Status>), zeabur_kube::ClusterError> {
    let mut unreadable = Vec::new();
    let objects = read_all(cluster, [read], Some(project), &mut unreadable)
        .await?
        .map(|[objects]| objects);
    Ok((objects, unreadable))
}

/// The databases, by engine, then name, each with what belongs to it.
fn with_members(
    mut items: Vec<Database>,
    members: &Members<'_>,
) -> Vec<(Database, DatabaseMembers)> {
    items.sort_by(|a, b| (a.id.engine, &a.id.name).cmp(&(b.id.engine, &b.id.name)));
    let with = |mut database: Database| {
        let (pods, claims) = members.of(&database.object);
        if database.id.engine == Engine::Dragonfly {
            read_master(&mut database, &pods, members);
        }
        let shell = database.terminal();
        let own = DatabaseMembers {
            claims,
            pods,
            shell,
        };
        (database, own)
    };
    items.into_iter().map(with).collect()
}

/// Gives a Dragonfly its master, which its operator names only with a pod label.
fn read_master(database: &mut Database, pods: &[PodSummary], members: &Members<'_>) {
    database.overview.primary = pods
        .iter()
        .find(|pod| {
            members
                .pod(&pod.name)
                .and_then(|pod| pod.metadata.labels.as_ref())
                .and_then(|labels| labels.get("role"))
                .is_some_and(|role| role == "master")
        })
        .map(|pod| pod.name.clone());
    // Replicas roll first. Show the master's version until it switches.
    let image = database
        .overview
        .primary
        .iter()
        .chain(pods.iter().map(|pod| &pod.name))
        .filter_map(|name| members.pod(name))
        .filter_map(|pod| pod.spec.as_ref())
        .flat_map(|spec| &spec.containers)
        .find(|container| container.name == "dragonfly")
        .and_then(|container| container.image.as_deref());
    if let Some(image) = image {
        zeabur_modules::dragonfly::running_image(database, image);
    }
}
