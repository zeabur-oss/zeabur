//! The object-storage capability in the API: `GET /projects/{p}/object-storage`.
//!
//! It lists the `SeaweedFS` Operator's stores in the project, with their buckets, where to
//! connect and the Secret holding the access key (see `zeabur_modules::seaweedfs`). The objects
//! are read as the person. An operator whose API is not served is "not installed"; a refused read
//! is named in `unreadable`. A store that does not read as its kind is one row that says so. No
//! Secret is read: the interface reveals the keys, as the person, only when asked (`POST
//! /projects/{p}/secrets/{name}/reveal`).
//!
//! Stores and buckets are created and deleted through plans, as kinds the cluster serves.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::seaweedfs::{self, ObjectStorage};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::backups::read_all;
use crate::projects::members::Members;

/// A project's object storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectObjectStorage {
    /// The operator's module (`seaweedfs-operator`).
    pub module: String,
    /// Why its objects could not be read: `404 NotFound` when its API is not served, the refusal
    /// when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The catalogue component that installs the operator.
    pub component: Option<zeabur_catalog::ComponentRef>,
    /// The stores, by name.
    pub items: Vec<ObjectStorage>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// The object storage of a project, read as the person.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage", tag = "projects",
    operation_id = "getProjectObjectStorage",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectObjectStorage), Problems<403>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectObjectStorage>, ApiError> {
    let catalog = crate::cluster::catalog::current(&state).await;
    let mut result = read(
        cluster.as_ref(),
        &catalog.components,
        &project,
        (state.clock)(),
    )
    .await?;
    if let Some(patch) = &catalog.store_patch {
        for store in &mut result.items {
            if patch.applies_to_store(store.image.as_deref()) {
                store.patch_version = Some(patch.version.clone());
            }
        }
    }
    Ok(Json(result))
}

async fn read(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    now: Timestamp,
) -> Result<ProjectObjectStorage, ApiError> {
    let failed = |e: zeabur_kube::ClusterError| {
        ApiError::from(e.into_problem(&format!("object storage of {project}")))
    };
    let mut unreadable = Vec::new();
    let read = read_all(
        cluster,
        [
            &seaweedfs::SEAWEEDS,
            &seaweedfs::BUCKETS,
            &seaweedfs::CREDENTIALS,
            &seaweedfs::IDENTITIES,
            &seaweedfs::POLICIES,
            &seaweedfs::BINDINGS,
        ],
        Some(project),
        &mut unreadable,
    )
    .await
    .map_err(failed)?;
    let (error, mut items) = match read {
        Ok([stores, buckets, credentials, identities, policies, bindings]) => (
            None,
            stores
                .iter()
                .map(|s| {
                    seaweedfs::object_storage(
                        project,
                        s,
                        &buckets,
                        &credentials,
                        seaweedfs::Iam {
                            identities: &identities,
                            policies: &policies,
                            bindings: &bindings,
                        },
                    )
                    .unwrap_or_else(|error| ObjectStorage::unreadable(project, s, &error))
                })
                .collect(),
        ),
        Err(error) => (Some(error), Vec::new()),
    };
    if !items.is_empty() {
        let members = Members::read(cluster, project, now).await.map_err(failed)?;
        for store in &mut items {
            let (pods, claims) = members.of(&store.object);
            store.pods = pods;
            store.claims = members.mounted_with(claims, seaweedfs::VOLUME_SERVER);
        }
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(ProjectObjectStorage {
        module: seaweedfs::MODULE.id.to_owned(),
        error,
        component: crate::cluster::modules::component(catalogue, &seaweedfs::MODULE),
        items,
        errors: unreadable,
    })
}
