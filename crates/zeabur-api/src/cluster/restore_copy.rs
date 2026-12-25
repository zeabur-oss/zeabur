//! What a project restore must tell the person before it runs: what the backup holds of the
//! project.
//!
//! - **The backup.** The lists come from Velero's list of the backup's objects, not from the
//!   project as it runs now (`backup_download::resource_list`). A Service is reached in the cluster
//!   as `<service>.<namespace>.svc` [k8s-dns], so a copy that keeps every value still reaches the
//!   original's Services. The plan names them, the Secrets to check, the CronJobs that a copy
//!   pauses, and the routes that come back in a last step.
//!
//! [k8s-dns]: https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/#namespaces-of-services

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::ResourceRef;
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_modules::velero::cluster::Inventory;

/// What a project restore reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RestoreCopy)]
pub struct Copy {
    /// The namespace restored.
    pub source: String,
    /// The namespace it is restored into.
    pub into: String,
    /// The original no longer exists, so the backup goes back under its own name.
    pub same_name: bool,
    /// What the backup holds of `source`; absent when Velero's list could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory: Option<Inventory>,
    /// Why Velero's list could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<zeabur_model::Status>,
}

/// The routes of a namespace.
pub(crate) fn routes() -> [ResourceRef; 2] {
    [
        ResourceRef::of::<Ingress>(),
        zeabur_modules::velero::cluster::HTTP_ROUTES.resource(),
    ]
}
