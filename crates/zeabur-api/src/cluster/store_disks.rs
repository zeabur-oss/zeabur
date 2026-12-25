//! The disk sizes that the VictoriaMetrics operator refuses for the stores of VictoriaMetrics
//! and VictoriaLogs.
//!
//! The operator never makes a store's claim smaller, and makes it larger only when its
//! `StorageClass` has `allowVolumeExpansion`. It answers any other size with an error, and then
//! applies no change to the store until the size is the claim's again [expand]. A plan that asks
//! for such a size says so at the setting, and no step is written.
//!
//! [expand]: https://github.com/VictoriaMetrics/operator/blob/v0.76.0/internal/controller/operator/factory/reconcile/statefulset_pvc_expand.go

use serde::Deserialize;
use zeabur_catalog_engine::inputs::ReleaseSettings;
use zeabur_catalog_engine::plan::Plan;
use zeabur_core::isolation::{LOG_STORE, METRICS_STORE, StoreFence};
use zeabur_core::message::Message;
use zeabur_core::quantity::bytes;
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, PersistentVolumeClaimSpec};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::{Cluster, ClusterExt};
use zeabur_modules::Read;

use super::components::ReleaseProblem;
use crate::error::ApiError;

/// A store whose disk size is a setting.
struct Store {
    component: &'static str,
    release: &'static str,
    /// The setting of the size, as [`ReleaseProblem::at`] names it.
    at: &'static str,
    read: Read,
    /// Its object has the name of the pods' `app.kubernetes.io/instance`, and its claim that of
    /// the Service.
    fence: &'static StoreFence,
}

const METRICS: Store = Store {
    component: "victoria-metrics",
    release: "k8s-stack",
    at: "vmsingle.spec.storage.resources.requests.storage",
    read: Read {
        group: "operator.victoriametrics.com",
        version: "v1beta1",
        resource: "vmsingles",
        kind: "VMSingle",
    },
    fence: &METRICS_STORE,
};

const LOGS: Store = Store {
    component: "victoria-logs",
    release: "logs",
    at: "storage",
    read: Read {
        group: "operator.victoriametrics.com",
        version: "v1",
        resource: "vlsingles",
        kind: "VLSingle",
    },
    fence: &LOG_STORE,
};

/// A `VMSingle` or `VLSingle`, or the values of a chart that writes one.
#[derive(Deserialize)]
struct StoreObject {
    spec: StoreSpec,
}

#[derive(Deserialize)]
struct StoreSpec {
    storage: Option<PersistentVolumeClaimSpec>,
}

#[derive(Deserialize)]
struct ChartValues {
    vmsingle: StoreObject,
}

fn size_of(claim: PersistentVolumeClaimSpec) -> Option<String> {
    let size = claim.resources?.requests?.remove("storage")?;
    Some(size.0)
}

impl StoreObject {
    fn size(self) -> Option<String> {
        size_of(self.spec.storage?)
    }
}

/// The size that `settings` give the metrics store: the person's, else the catalog's.
fn metrics_size(settings: &ReleaseSettings) -> Option<String> {
    [&settings.layer, &settings.catalog]
        .into_iter()
        .find_map(|values| ChartValues::deserialize(values).ok()?.vmsingle.size())
}

/// The size of the log store that `plan` writes.
fn logs_size(plan: &Plan) -> Option<String> {
    plan.steps
        .iter()
        .flat_map(|step| &step.writes)
        .filter(|write| {
            let types = write.object.types.as_ref();
            types.is_some_and(|t| t.kind == LOGS.read.kind)
        })
        .find_map(|write| StoreObject::deserialize(&write.object.data).ok()?.size())
}

/// The refusals of the disk sizes that `plan` changes, each with the component and the release it
/// is of.
pub(super) async fn refused(
    cluster: &dyn Cluster,
    plan: &Plan,
) -> Result<Vec<(&'static str, &'static str, ReleaseProblem)>, ApiError> {
    let metrics = plan
        .settings
        .iter()
        .find(|r| r.component == METRICS.component && r.release == METRICS.release)
        .and_then(metrics_size);
    let mut found = Vec::new();
    for (store, size) in [(METRICS, metrics), (LOGS, logs_size(plan))] {
        if let Some(size) = size
            && let Some(problem) = refusal(cluster, &store, &size).await?
        {
            found.push((store.component, store.release, problem));
        }
    }
    Ok(found)
}

async fn refusal(
    cluster: &dyn Cluster,
    store: &Store,
    size: &str,
) -> Result<Option<ReleaseProblem>, ApiError> {
    let fence = store.fence;
    let object = cluster
        .find_object(&store.read.resource(), Some(fence.namespace), fence.pods.1)
        .await
        .map_err(|e| ApiError::from(e.into_problem(store.read.kind)))?;
    let now = object.and_then(|o| StoreObject::deserialize(&o.data).ok()?.size());
    // A plan that keeps the size makes nothing worse, also where the claim was grown by hand.
    if now.as_deref().and_then(bytes) == bytes(size) {
        return Ok(None);
    }
    let claim = cluster
        .find::<PersistentVolumeClaim>(Some(fence.namespace), fence.service)
        .await
        .map_err(|e| ApiError::from(e.into_problem("the store's PersistentVolumeClaim")))?;
    let Some(claim) = claim.and_then(|c| c.spec) else {
        return Ok(None);
    };
    let class = claim.storage_class_name.clone().unwrap_or_default();
    let Some(held) = size_of(claim) else {
        return Ok(None);
    };
    let (Some(asked), Some(has)) = (bytes(size), bytes(&held)) else {
        return Ok(None);
    };
    if asked == has {
        return Ok(None);
    }
    if asked < has {
        return Ok(Some(ReleaseProblem {
            at: store.at.to_owned(),
            detail: format!(
                "{}: the disk is {held}, and a disk can't shrink. Choose that size or a larger one.",
                store.at
            ),
            summary: Some(Message::new("problem.summary.diskShrinks").with("size", held)),
        }));
    }
    let expands = cluster
        .find::<StorageClass>(None, &class)
        .await
        .map_err(|e| ApiError::from(e.into_problem("the StorageClass")))?
        .is_some_and(|c| c.allow_volume_expansion == Some(true));
    Ok((!expands).then(|| ReleaseProblem {
        at: store.at.to_owned(),
        detail: format!(
            "{}: the disk is {held}, and the storage class {class} can't make it larger. Keep \
             that size.",
            store.at
        ),
        summary: Some(
            Message::new("problem.summary.diskFixed")
                .with("size", held)
                .with("storageClass", class),
        ),
    }))
}
