//! Where each object of a project belongs ([`zeabur_graph::placement`]), read fresh as the person.
//!
//! The read is the project's objects, the objects of every kind a catalog component declares a
//! placement for, and the owners they name.
//!
//! Only the declared kinds are read besides the project's own lists, at the declared version.
//! A kind the cluster does not serve is left out; a kind the person may not list is named in
//! `unreadable`.
//!
//! Each kind with objects in Other resources is then listed once more as kube-apiserver's Table
//! rendering, for the columns `kubectl get` prints; a kind that cannot be read so has none, and a
//! refused read is named in `unreadable`.

use std::collections::BTreeSet;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::format::placement::Placement as Declaration;
use zeabur_core::problem::Status;
use zeabur_graph::DeclaredObject;
use zeabur_kube::{Cluster, ResourceRef, ServedResource};
use zeabur_model::adapters::api_group;
use zeabur_model::placement::ProjectPlacement;
use zeabur_model::readiness::GenericStatus;

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// How many declared kinds are read at the same time.
const CONCURRENCY: usize = 8;

/// The objects of a project, placed.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlacementDocument {
    /// The roots and Other resources.
    #[serde(flatten)]
    pub placement: ProjectPlacement,
    /// The kinds the person could not read; their objects are missing.
    pub errors: Vec<Status>,
}

/// Where each object of a project belongs: under a service, database or volume and on one of its
/// tabs, or in Other resources.
#[utoipa::path(get, path = "/api/v1/projects/{project}/placement", tag = "projects",
    operation_id = "getProjectPlacement",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = PlacementDocument), Problems<403>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<PlacementDocument>, ApiError> {
    let catalog = crate::cluster::catalog::current(&state).await;
    let declarations: Vec<Declaration> = catalog
        .snapshot
        .iter()
        .flat_map(|snapshot| snapshot.components.values())
        .flat_map(|file| file.declaration.placement.iter().cloned())
        .collect();
    let objects = cluster
        .namespace_objects(&project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let (mut snapshot, mut unreadable) = super::snapshot(objects, (state.clock)());
    let mut served = if declarations.is_empty() {
        Vec::new()
    } else {
        discover(cluster.as_ref(), &mut unreadable).await
    };
    snapshot.declared = read(
        cluster.as_ref(),
        &project,
        &served,
        &declarations,
        &mut unreadable,
    )
    .await;
    super::owners::read(cluster.as_ref(), &mut snapshot).await;
    let mut placement = zeabur_graph::placement::place(&snapshot, &declarations);
    if declarations.is_empty() && !placement.other.is_empty() {
        served = discover(cluster.as_ref(), &mut unreadable).await;
    }
    add_columns(
        cluster.as_ref(),
        &project,
        &served,
        &mut placement,
        &mut unreadable,
    )
    .await;
    Ok(Json(PlacementDocument {
        placement,
        errors: unreadable,
    }))
}

async fn discover(cluster: &dyn Cluster, unreadable: &mut Vec<Status>) -> Vec<ServedResource> {
    cluster.served_resources().await.unwrap_or_else(|error| {
        unreadable.push(read_status(error));
        Vec::new()
    })
}

fn read_status(error: zeabur_kube::ClusterError) -> Status {
    use zeabur_kube::ClusterError;
    match error {
        ClusterError::Status(status) => status,
        ClusterError::Transport(_) => {
            Status::new(503, "ServiceUnavailable", "Cannot reach kube-apiserver.")
        }
        ClusterError::Decode(_) => Status::new(
            502,
            "BadGateway",
            "Cannot read the response from kube-apiserver.",
        ),
        ClusterError::InvalidName(_) => Status::new(404, "NotFound", "Invalid resource name."),
    }
}

/// The served resource of the namespaced kind `api_version` `kind`, at that version.
fn resource_of(served: &[ServedResource], api_version: &str, kind: &str) -> Option<ResourceRef> {
    let group = api_group(api_version);
    let found = served
        .iter()
        .find(|s| s.namespaced && s.group == group && s.kind == kind)?;
    let version = api_version.rsplit('/').next().unwrap_or(api_version);
    Some(ResourceRef::new(group, version, &found.resource, kind))
}

/// The printer columns of each kind in Other resources, and its objects' cells.
async fn add_columns(
    cluster: &dyn Cluster,
    namespace: &str,
    served: &[ServedResource],
    placement: &mut ProjectPlacement,
    unreadable: &mut Vec<Status>,
) {
    let kinds: BTreeSet<(String, String)> = placement
        .other
        .iter()
        .map(|o| (o.api_version.clone(), o.object.kind.clone()))
        .collect();
    let tables: Vec<_> =
        futures_util::stream::iter(kinds.into_iter().filter_map(|(api_version, kind)| {
            let resource = resource_of(served, &api_version, &kind)?;
            Some((api_version, kind, resource))
        }))
        .map(|(api_version, kind, resource)| async move {
            let table = cluster.list_table(&resource, namespace).await;
            (api_version, kind, table)
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    for (api_version, kind, table) in tables {
        match table {
            Ok(Some(table)) => placement.add_table(&api_version, &kind, table),
            Err(error) => unreadable.push(read_status(error)),
            Ok(None) => {}
        }
    }
}

/// The objects of each declared kind in `namespace`.
#[expect(
    clippy::disallowed_methods,
    reason = "a module reads any kind through the generic list path"
)]
async fn read(
    cluster: &dyn Cluster,
    namespace: &str,
    served: &[ServedResource],
    declarations: &[Declaration],
    unreadable: &mut Vec<Status>,
) -> Vec<DeclaredObject> {
    let kinds: BTreeSet<(&str, &str)> = declarations
        .iter()
        .map(|d| (d.api_version.as_str(), d.kind.as_str()))
        .collect();
    let resources: Vec<(String, ResourceRef)> = kinds
        .into_iter()
        .filter_map(|(api_version, kind)| {
            Some((
                api_version.to_owned(),
                resource_of(served, api_version, kind)?,
            ))
        })
        .collect();
    let lists: Vec<_> = futures_util::stream::iter(resources)
        .map(|(api_version, resource)| async move {
            let listed = cluster.list_objects(&resource, Some(namespace)).await;
            (api_version, resource, listed)
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    let mut out = Vec::new();
    for (api_version, resource, listed) in lists {
        match listed {
            Ok(Some(objects)) => out.extend(objects.into_iter().filter_map(|object| {
                let value = serde_json::to_value(&object).ok()?;
                let status: GenericStatus = value
                    .get("status")
                    .and_then(|status| serde_json::from_value(status.clone()).ok())
                    .unwrap_or_default();
                Some(DeclaredObject {
                    api_version: api_version.clone(),
                    kind: resource.kind.clone(),
                    metadata: object.metadata,
                    status,
                    object: value,
                })
            })),
            Err(error) => {
                unreadable.push(crate::views::refused(
                    &resource.group,
                    &resource.resource,
                    read_status(error),
                ));
            }
            Ok(None) => {}
        }
    }
    out
}
