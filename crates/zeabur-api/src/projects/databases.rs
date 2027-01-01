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
use zeabur_model::adapters::Conventions;
use zeabur_model::adapters::group::group_with;
use zeabur_model::{PodSummary, Provenance, Reader, ServiceStatus};
use zeabur_modules::database_backups::Current;
use zeabur_modules::database_standing::{Abilities, standing};
use zeabur_modules::databases::{
    AppUser, Connection, Database, DatabaseProvider, DatabaseShell, Engine, Objects, PROVIDERS,
    RestoreStage,
};
use zeabur_modules::{Read, databases, mariadb_operator, moco, percona_mongodb};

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
    pub items: Vec<Database>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// How long the project document waits for an operator's databases.
pub(crate) const WITHIN: Duration = Duration::from_secs(3);

/// A database in the project document.
///
/// It has what the pages that list it, connect a service to it or open a terminal in it need.
/// `GET /projects/{project}/databases` adds its backups, its restore and its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseSummary {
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
    /// The group it is listed in, from its labels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// How it is, for its status dot and word.
    pub status: ServiceStatus,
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
    /// The size of each member's volume, as asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
    /// The `StorageClass` of each member's volume, as asked for; absent for the cluster's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// The PersistentVolumeClaims it owns, by name; empty when they cannot be read.
    pub claims: Vec<String>,
    /// Where and as whom to connect.
    pub connection: Connection,
    /// The user a service connects as; absent when the database has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<AppUser>,
    /// Where a terminal opens in it, and what runs there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<DatabaseShell>,
    /// The pods it owns, by name; empty when they cannot be read.
    pub pods: Vec<PodSummary>,
    /// Zeabur shows it and edits its YAML, but does not create, delete, back up, restore or
    /// export it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unmanaged: bool,
    /// The services that use it, whichever tool manages them. The project's `errors` name the
    /// kinds of workload that could not be read, so some of them can be missing.
    pub readers: Vec<Reader>,
    /// The fields that do not read, or, naming no field, why the object does not read at all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

impl From<Database> for DatabaseSummary {
    fn from(database: Database) -> Self {
        Self {
            origin: database.origin,
            engine: database.engine,
            provider: database.provider,
            api_version: database.api_version,
            api_group: database.api_group,
            api_group_version: database.api_group_version,
            kind: database.kind,
            resource: database.resource,
            name: database.name,
            display_name: database.display_name,
            provenance: database.provenance,
            group: database.group,
            status: database.state.status(),
            members: database.members,
            ready: database.ready,
            primary: database.primary,
            version: database.version,
            storage: database.storage,
            storage_class: database.storage_class,
            claims: database.claims,
            connection: database.connection,
            app: database.app,
            shell: database.shell,
            pods: database.pods,
            unmanaged: database.unmanaged,
            readers: Vec::new(),
            errors: database.errors,
        }
    }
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
            mut items,
            errors,
            ..
        } = found;
        if !items.is_empty() {
            add_members(&mut items, &Members::of_project(snapshot));
            sort(&mut items);
        }
        Self {
            operators,
            items: items.into_iter().map(DatabaseSummary::from).collect(),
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
    let catalog = crate::cluster::catalog::current(&state).await;
    let mut result = read(
        cluster.as_ref(),
        &catalog.components,
        &project,
        (state.clock)(),
    )
    .await?;
    for database in &mut result.items {
        if !database.unmanaged
            && let Some(patch) = catalog.database_patches.get(&database.engine)
            && patch.updates(database)
        {
            database.patch_version = Some(patch.version.clone());
        }
    }
    Ok(Json(result))
}

pub(crate) async fn read(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    now: Timestamp,
) -> Result<ProjectDatabases, ApiError> {
    let failed = |e: zeabur_kube::ClusterError| {
        ApiError::from(e.into_problem(&format!("databases of {project}")))
    };
    let Found {
        operators,
        mut items,
        errors: unreadable,
        ..
    } = read_found(cluster, catalogue, project, |_| true)
        .await
        .map_err(failed)?;
    check_maria_restores(cluster, project, &mut items).await;
    add_standings(&mut items, &operators, now);
    for database in &mut items {
        database.backups.current = Current::of(database);
        if !database.unmanaged {
            database.backup_abilities = Abilities::of(database.engine);
        }
    }
    if !items.is_empty() {
        let members = Members::read(cluster, project, now).await.map_err(failed)?;
        add_members(&mut items, &members);
        explain_mysql_restores(cluster, project, &mut items, &members).await;
    }
    sort(&mut items);
    Ok(ProjectDatabases {
        operators,
        items,
        errors: unreadable,
    })
}

/// Says how the backups of each database stand. `operators` are those it was read from.
pub(crate) fn add_standings(
    items: &mut [Database],
    operators: &[DatabaseOperator],
    now: Timestamp,
) {
    for database in items {
        let unread = operators
            .iter()
            .find(|o| o.module == database.provider)
            .and_then(|o| o.backups_error.as_ref());
        database.backups.standing = standing(database, unread, now);
    }
}

/// Reads why each failed MySQL restore failed: only the log of its Job says.
async fn explain_mysql_restores(
    cluster: &dyn Cluster,
    project: &str,
    items: &mut [Database],
    members: &Members<'_>,
) {
    let failed = items.iter_mut().filter(|db| {
        db.engine == Engine::Mysql
            && db
                .restored
                .as_ref()
                .is_some_and(|restored| restored.stage == RestoreStage::Failed)
    });
    join_all(failed.map(|copy| async move {
        let job = moco::restore_job(&copy.name);
        let Some(pod) = copy.pods.iter().find(|pod| {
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
                for copy in copies.into_iter().filter_map(|db| db.restored.as_mut()) {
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
                    let mut database = (provider.database)(project, c, with)
                        .unwrap_or_else(|error| Database::unreadable(provider, project, c, &error));
                    if let Some(copy) = &mut database.restored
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
                    database.group = group_with(c.metadata.labels.as_ref(), &Conventions::ZEABUR)
                        .map(str::to_owned);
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

fn sort(items: &mut [Database]) {
    items.sort_by(|a, b| (a.engine, &a.name).cmp(&(b.engine, &b.name)));
}

/// Gives each database the pods and claims it owns, and where its terminal opens.
fn add_members(items: &mut [Database], members: &Members<'_>) {
    for database in items {
        add_members_of(database, members);
        database.shell = Some(database.terminal());
    }
}

/// Gives a database the pods and claims it owns, and Dragonfly its master.
fn add_members_of(database: &mut Database, members: &Members<'_>) {
    (database.pods, database.claims) = members.of(&database.object);
    // The Dragonfly Operator names its master only with a pod label.
    if database.engine == Engine::Dragonfly {
        database.primary = database
            .pods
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
            .primary
            .iter()
            .chain(database.pods.iter().map(|pod| &pod.name))
            .filter_map(|name| members.pod(name))
            .filter_map(|pod| pod.spec.as_ref())
            .flat_map(|spec| &spec.containers)
            .find(|container| container.name == "dragonfly")
            .and_then(|container| container.image.as_deref());
        if let Some(image) = image {
            zeabur_modules::dragonfly::running_image(database, image);
        }
    }
}
