//! The forms that change object storage, as the plan opens them: `createBucket`, `deleteBucket`
//! and `growObjectStorage`.

use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::kernel::s3::is_bucket_name;
use zeabur_modules::merge_patch::{diff, object, spec_of};
use zeabur_modules::seaweedfs::{self, writes};
use zeabur_plan::{Change, ResourceRef};

use super::database_forms::check_storage;
use super::volume_backups::{created, internal, missing, refused};
use crate::error::{ApiError, get_read, read_problem};

fn resource(plural: &str) -> ResourceRef {
    ResourceRef {
        group: seaweedfs::SEAWEEDS.group.to_owned(),
        version: seaweedfs::SEAWEEDS.version.to_owned(),
        resource: plural.to_owned(),
    }
}

/// The `create` of the bucket `bucket` of the store `store`, which the store's user may use.
pub(crate) fn create_bucket(store: &str, bucket: &str) -> Result<Change, ApiError> {
    if !is_bucket_name(bucket) {
        return Err(refused(format!(
            "{bucket:?} is not a bucket name: 3 to 63 lower-case letters, digits, dots and hyphens."
        )));
    }
    created(&writes::bucket(store, bucket), "Bucket")
}

/// The delete of the `Bucket` `name`, with its contents.
pub(crate) fn delete_bucket(name: &str) -> Change {
    Change::Delete {
        resource: resource(seaweedfs::BUCKETS.resource),
        name: name.to_owned(),
        resource_version: None,
        owned: false,
        with: None,
    }
}

/// The edit that grows the volume servers' disks of the store `store` to `storage`, and the
/// volumes to fill them, read as the person; the operator grows each claim in place.
pub(crate) async fn open_grow(
    cluster: &dyn Cluster,
    project: &str,
    store: &str,
    storage: &str,
) -> Result<Option<Change>, ApiError> {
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
    let current = before
        .volume
        .as_ref()
        .and_then(|v| v.requests.as_ref())
        .and_then(|r| r.get("storage"))
        .and_then(|s| s.as_str());
    let storage = storage.trim();
    check_storage(current, storage)?;
    let mut after = before.clone();
    writes::grow(&mut after, storage);
    let patch = diff(
        &object(&after).map_err(|e| internal(read.kind, &e))?,
        &object(&before).map_err(|e| internal(read.kind, &e))?,
    );
    if patch.is_empty() {
        return Ok(None);
    }
    let yaml = serde_json::to_string(&serde_json::json!({
        "apiVersion": format!("{}/{}", read.group, read.version),
        "kind": read.kind,
        "metadata": {"name": store},
        "spec": patch,
    }))
    .map_err(|e| internal(read.kind, &e))?;
    Ok(Some(Change::Edit {
        resource: resource(read.resource),
        name: store.to_owned(),
        yaml,
        spec_only: true,
    }))
}
