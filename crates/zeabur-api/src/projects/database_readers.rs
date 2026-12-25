//! The services that read a database: `GET /projects/{p}/databases/{engine}/{name}/readers`.
//!
//! A page asks before it says that a database can go: one restored from another names who still
//! reads the original.

use std::collections::BTreeSet;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::OwnerGraph;
use zeabur_model::{WorkloadKind, WorkloadRef, WorkloadSummary};
use zeabur_modules::databases::Engine;

use super::database_changes::find_with_backups;
use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The services that read a database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseReaders {
    /// Each service that reads the database's Secrets (`env`, `envFrom` or a volume) or names its
    /// host in a variable, whichever tool manages it. Finished Jobs and the workloads of the
    /// database's operator are left out.
    pub items: Vec<WorkloadRef>,
    /// The kinds of workload that could not be read: `items` may miss some of them.
    pub errors: Vec<Status>,
}

/// A Job that ended: its pods read nothing any more.
fn finished(workload: &WorkloadSummary) -> bool {
    workload.kind == WorkloadKind::Job
        && workload
            .conditions
            .iter()
            .any(|c| matches!(c.type_.as_str(), "Complete" | "Failed") && c.status == "True")
}

/// The services that read a database, read as the person.
#[utoipa::path(get, path = "/api/v1/projects/{project}/databases/{engine}/{name}/readers", tag = "projects",
    operation_id = "getDatabaseReaders",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql`, `mariadb` or `dragonfly`"),
           ("name" = String, Path, description = "The database")),
    responses((status = 200, body = DatabaseReaders), Problems<403>, Problems<404>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
) -> Result<Json<DatabaseReaders>, ApiError> {
    let cluster = cluster.as_ref();
    let (database, _) = find_with_backups(cluster, &project, engine, &name).await?;
    let mut objects = cluster
        .namespace_objects(&project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let errors = std::mem::take(&mut objects.unreadable)
        .into_iter()
        .filter(|u| {
            matches!(
                u.request.resource.as_str(),
                "deployments" | "statefulsets" | "daemonsets" | "jobs" | "cronjobs"
            )
        })
        .map(Status::from)
        .collect();
    let (snapshot, _) = crate::projects::snapshot(objects, (state.clock)());
    let graph = OwnerGraph::new(&snapshot);
    // Its members, backups and restores belong to objects of its operator.
    let of_operator: BTreeSet<WorkloadRef> = graph
        .nodes()
        .filter(|key| graph.root(key).group == database.api_group)
        .filter_map(|key| {
            Some(WorkloadRef {
                kind: WorkloadKind::parse(&key.kind)?,
                name: key.name.clone(),
            })
        })
        .collect();
    let connection = &database.connection;
    let mut secrets = vec![connection.secret_name.as_str()];
    secrets.extend(database.app.as_ref().map(|app| app.secret_name.as_str()));
    // The host is `<service>.<namespace>.svc`.
    let host = connection.host.split('.').next().unwrap_or_default();
    let mut services = zeabur_graph::project(&snapshot).services;
    services.retain(|service| !finished(&service.workload));
    let items = zeabur_graph::readers(&project, &services, &secrets, host)
        .into_iter()
        .filter(|reader| !of_operator.contains(reader))
        .collect();
    Ok(Json(DatabaseReaders { items, errors }))
}
