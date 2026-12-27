//! The changes to running object storage, each read as the person. Nothing is written: the web
//! plans the changes of the [`Draft`].
//!
//! - `POST …/object-storage/{store}/buckets/plan`: the `create` of a bucket.
//! - `POST …/object-storage/{store}/buckets/{bucket}/delete/plan`: the delete of a bucket, with its
//!   contents.
//! - `POST …/object-storage/{store}/storage/plan`: the volume servers' disks grown.
//! - `POST …/object-storage/{store}/update/plan`: the image of the catalog's newer release.

use axum::extract::State;
use serde::Deserialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::kernel::s3::is_bucket_name;
use zeabur_modules::databases::check_storage;
use zeabur_modules::merge_patch::{diff, object, spec_of};
use zeabur_modules::seaweedfs::{self, writes};
use zeabur_plan::{Change, Draft, ResourceRef};

use super::backups::read_all;
use super::volume_backups::{created, internal, missing, refused};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// A new bucket of a store.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
pub struct NewBucketForm {
    /// The bucket's S3 name.
    pub bucket: String,
}

/// The size of a store's disks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
pub struct StoreStorageForm {
    /// Each volume server's disk, a quantity such as `20Gi`; it only grows.
    pub storage: String,
}

pub(super) fn not_a_bucket(name: &str) -> String {
    format!("{name:?} is not a bucket name: 3 to 63 lower-case letters, digits, dots and hyphens.")
}

fn resource(plural: &str) -> ResourceRef {
    ResourceRef {
        group: seaweedfs::SEAWEEDS.group.to_owned(),
        version: seaweedfs::SEAWEEDS.version.to_owned(),
        resource: plural.to_owned(),
    }
}

/// The store `store` of `project`, read as the person with its buckets.
async fn find(
    cluster: &dyn Cluster,
    project: &str,
    store: &str,
) -> Result<seaweedfs::ObjectStorage, ApiError> {
    let read = read_all(
        cluster,
        [&seaweedfs::SEAWEEDS, &seaweedfs::BUCKETS],
        Some(project),
        &mut Vec::new(),
    )
    .await
    .map_err(|e| ApiError::from(e.into_problem(&format!("object storage of {project}"))))?
    .map_err(|status| {
        ApiError::from(Problem::new(
            Kind::from_status(&status.reason, status.code),
            status.message,
        ))
    })?;
    let [stores, buckets] = read;
    let seaweed = stores
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(store))
        .ok_or_else(|| missing(project, &format!("object storage {store}")))?;
    let iam = seaweedfs::Iam {
        identities: &[],
        policies: &[],
        bindings: &[],
    };
    seaweedfs::object_storage(project, seaweed, &buckets, &[], iam)
        .map_err(|error| ApiError::from(Problem::new(Kind::Invalid, error.to_string())))
}

/// The `create` of the bucket of `form` in the store `store`, which the store's user reads and
/// writes. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/plan", tag = "projects",
    operation_id = "planNewBucket",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("store" = String, Path, description = "The store")),
    request_body = NewBucketForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<409>, Problems<422>))]
pub(crate) async fn create_bucket(
    Person(cluster): Person,
    Path((project, store)): Path<(String, String)>,
    Json(form): Json<NewBucketForm>,
) -> Result<Json<Draft>, ApiError> {
    let bucket = form.bucket.trim();
    if !is_bucket_name(bucket) {
        return Err(refused(not_a_bucket(bucket)));
    }
    let found = find(cluster.as_ref(), &project, &store).await?;
    if found.buckets.iter().any(|b| b.s3_name == bucket) {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!("Store {store} has a bucket {bucket} already."),
        )));
    }
    let change = created(&writes::bucket(&store, bucket), "Bucket")?;
    Ok(Json(Draft::of(vec![change])))
}

/// The delete of the bucket `bucket` of the store `store`, with its contents. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/delete/plan", tag = "projects",
    operation_id = "planDeleteBucket",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("store" = String, Path, description = "The store"),
           ("bucket" = String, Path, description = "The bucket's S3 name")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>))]
pub(crate) async fn delete_bucket(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
) -> Result<Json<Draft>, ApiError> {
    let found = find(cluster.as_ref(), &project, &store).await?;
    let object = found
        .buckets
        .into_iter()
        .find(|b| b.s3_name == bucket)
        .ok_or_else(|| missing(&project, &format!("bucket {bucket} in store {store}")))?;
    Ok(Json(Draft::of(vec![Change::Delete {
        resource: resource(seaweedfs::BUCKETS.resource),
        name: object.name,
        resource_version: None,
        uid: None,
        owned: false,
        with: None,
    }])))
}

/// The edit that grows the volume servers' disks of the store `store` to the size of `form`, and
/// the volumes to fill them, read as the person; the operator grows each claim in place. Nothing
/// is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/storage/plan", tag = "projects",
    operation_id = "planStoreStorage",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("store" = String, Path, description = "The store")),
    request_body = StoreStorageForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn storage(
    Person(cluster): Person,
    Path((project, store)): Path<(String, String)>,
    Json(form): Json<StoreStorageForm>,
) -> Result<Json<Draft>, ApiError> {
    let storage = form.storage.trim();
    edit_store(cluster.as_ref(), &project, &store, |spec| {
        let current = spec
            .volume
            .as_ref()
            .and_then(|v| v.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .and_then(|s| s.as_str());
        check_storage(current, storage).map_err(refused)?;
        writes::grow(spec, storage);
        Ok(())
    })
    .await
}

/// The version the person saw in settings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
pub struct StoreUpdateForm {
    /// The requested release.
    pub version: String,
}

/// The edit that gives the store `store` the image of the catalog's newer release, read as the
/// person. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/update/plan", tag = "projects",
    operation_id = "planStoreUpdate",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("store" = String, Path, description = "The store")),
    request_body = StoreUpdateForm,
    responses((status = 200, body = Draft), Problems<403>, Problems<404>, Problems<422>))]
pub(crate) async fn update(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store)): Path<(String, String)>,
    Json(form): Json<StoreUpdateForm>,
) -> Result<Json<Draft>, ApiError> {
    let catalog = crate::cluster::catalog::current(&state).await;
    edit_store(cluster.as_ref(), &project, &store, |spec| {
        let patch = catalog
            .store_patch
            .as_ref()
            .filter(|p| p.version == form.version && p.applies_to_store(spec.image.as_deref()))
            .ok_or_else(|| {
                refused(format!(
                    "Version {} is not available for {store}. Reload the settings.",
                    form.version
                ))
            })?;
        spec.image = Some(patch.image.clone());
        Ok(())
    })
    .await
}

/// The spec of the store `store`, read as the person, edited by `change`; no change when it
/// stays as it is.
async fn edit_store(
    cluster: &dyn Cluster,
    project: &str,
    store: &str,
    change: impl FnOnce(&mut writes::StoreEdit) -> Result<(), ApiError>,
) -> Result<Json<Draft>, ApiError> {
    let read = &seaweedfs::SEAWEEDS;
    let live = cluster
        .find_object(&read.resource(), Some(project), store)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("object storage {store}"),
                get_read(read.group, read.resource, Some(project), store),
            )
        })?
        .ok_or_else(|| missing(project, &format!("object storage {store}")))?;
    let before: writes::StoreEdit = spec_of(&live.data).map_err(|e| internal(read.kind, &e))?;
    let mut after = before.clone();
    change(&mut after)?;
    let patch = diff(
        &object(&after).map_err(|e| internal(read.kind, &e))?,
        &object(&before).map_err(|e| internal(read.kind, &e))?,
    );
    if patch.is_empty() {
        return Ok(Json(Draft::of(Vec::new())));
    }
    let yaml = serde_json::to_string(&serde_json::json!({
        "apiVersion": format!("{}/{}", read.group, read.version),
        "kind": read.kind,
        "metadata": {"name": store},
        "spec": patch,
    }))
    .map_err(|e| internal(read.kind, &e))?;
    Ok(Json(Draft::of(vec![Change::Edit {
        resource: resource(read.resource),
        name: store.to_owned(),
        yaml,
        base: None,
        spec_only: true,
    }])))
}
