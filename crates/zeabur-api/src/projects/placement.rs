//! What each object of a project belongs to and how the objects relate
//! ([`zeabur_graph::placement`]), read fresh as the person.
//!
//! The read is the project's objects, the objects of every kind a catalog component declares a
//! placement for and of every database operator's kind, and the owners they name.
//!
//! No other custom kind is read. A declared kind is read at the declared version, and one the
//! cluster does not serve is left out. A kind the person may not list is named in `errors`, and
//! an object that only it could place says that this is not known.
//!
//! Each kind with objects in Other resources is then listed once more as kube-apiserver's Table
//! rendering, for the columns `kubectl get` prints; a kind that cannot be read so has none, and a
//! refused read is named in `errors`.

use std::collections::BTreeSet;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::format::placement::Placement as Declaration;
use zeabur_core::problem::Status;
use zeabur_graph::DeclaredObject;
use zeabur_graph::placement::{Input, LISTED_KINDS};
use zeabur_kube::{Cluster, ClusterExt as _, NamespaceObjects, ResourceRef, ServedResource};
use zeabur_model::adapters::operators::database_engine;
use zeabur_model::kernel::object::api_group;
use zeabur_model::placement::{KindRef, ProjectPlacement};
use zeabur_model::readiness::GenericStatus;

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// How many custom kinds are read at the same time.
const CONCURRENCY: usize = 8;

/// A project's objects, their relations, and its Other resources.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlacementDocument {
    /// The objects, their relations and the Other resources.
    #[serde(flatten)]
    pub placement: ProjectPlacement,
    /// The kinds the person could not read; their objects are missing.
    pub errors: Vec<Status>,
}

/// What each object of a project belongs to, the relations between the objects, and the custom
/// objects that belong to nothing.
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
    let mut read_kinds = listed_kinds(&objects);
    let http_routes = objects.http_routes.clone();
    let (mut snapshot, mut unreadable) = super::snapshot(objects, (state.clock)());
    let served = discover(cluster.as_ref(), &mut unreadable).await;
    let kinds = kinds_to_read(&served, &declarations);
    snapshot.declared = read(
        cluster.as_ref(),
        &project,
        kinds,
        &mut read_kinds,
        &mut unreadable,
    )
    .await;
    snapshot.owners = super::owners::read(cluster.as_ref(), &snapshot).await;
    let mut placement = zeabur_graph::placement::place(&Input {
        snapshot: &snapshot,
        http_routes: &http_routes,
        declarations: &declarations,
        read_kinds: &read_kinds,
    });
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

/// The kinds of a project's own lists that `objects` holds in full.
fn listed_kinds(objects: &NamespaceObjects) -> BTreeSet<KindRef> {
    LISTED_KINDS
        .iter()
        .filter(|kind| {
            !objects.unreadable.iter().any(|unread| {
                unread.request.group == kind.group && unread.request.resource == kind.resource
            })
        })
        .map(|kind| KindRef::new(kind.group, kind.kind))
        .collect()
}

/// The custom kinds to read: the declared ones, at the declared version, and those of database
/// operators.
fn kinds_to_read(
    served: &[ServedResource],
    declarations: &[Declaration],
) -> BTreeSet<(String, ResourceRef)> {
    let declared = declarations.iter().filter_map(|d| {
        let resource = resource_of(served, &d.api_version, &d.kind)?;
        Some((d.api_version.clone(), resource))
    });
    let databases = served
        .iter()
        .filter(|s| s.namespaced && database_engine(&s.group, &s.kind).is_some())
        .filter(|s| {
            !declarations
                .iter()
                .any(|d| api_group(&d.api_version) == s.group && d.kind == s.kind)
        })
        .map(|s| {
            let resource = s.as_ref();
            (resource.api_version(), resource)
        });
    declared.chain(databases).collect()
}

async fn discover(cluster: &dyn Cluster, unreadable: &mut Vec<Status>) -> Vec<ServedResource> {
    cluster.served_resources().await.unwrap_or_else(|error| {
        unreadable.push(crate::views::status_of(error));
        Vec::new()
    })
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
            let table = cluster.list_table(&resource, Some(namespace)).await;
            (api_version, kind, table)
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    for (api_version, kind, table) in tables {
        match table {
            Ok(Some(table)) => placement.add_table(&api_version, &kind, table),
            Err(error) => unreadable.push(crate::views::status_of(error)),
            Ok(None) => {}
        }
    }
}

/// The objects of each of `kinds` in `namespace`. Adds the kinds that were read to `read_kinds`.
#[expect(
    clippy::disallowed_methods,
    reason = "a module reads any kind through the generic list path"
)]
async fn read(
    cluster: &dyn Cluster,
    namespace: &str,
    kinds: BTreeSet<(String, ResourceRef)>,
    read_kinds: &mut BTreeSet<KindRef>,
    unreadable: &mut Vec<Status>,
) -> Vec<DeclaredObject> {
    let lists: Vec<_> = futures_util::stream::iter(kinds)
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
            Ok(Some(objects)) => {
                read_kinds.insert(KindRef::new(&resource.group, &resource.kind));
                out.extend(objects.into_iter().filter_map(|object| {
                    let value = serde_json::to_value(&object).ok()?;
                    let status: GenericStatus = value
                        .get("status")
                        .and_then(|status| serde_json::from_value(status.clone()).ok())
                        .unwrap_or_default();
                    Some(DeclaredObject {
                        api_version: api_version.clone(),
                        kind: resource.kind.clone(),
                        resource: resource.resource.clone(),
                        metadata: object.metadata,
                        status,
                        object: value,
                    })
                }));
            }
            Err(error) => {
                unreadable.push(crate::views::unread(
                    resource.listed_in(Some(namespace)),
                    error,
                ));
            }
            Ok(None) => {}
        }
    }
    out
}
