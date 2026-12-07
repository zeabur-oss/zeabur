//! cert-manager's `ClusterIssuers` as the cluster page lists them (see
//! [`zeabur_modules::cert_manager`]).
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/issuers` | the `ClusterIssuers` with whether each is ready, or that cert-manager is not installed |
//!
//! Everything is read as the person; RBAC on `clusterissuers` decides.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_modules::Reading;
use zeabur_modules::cert_manager::{self as cm, IssuerView};

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};

/// The cluster's `ClusterIssuers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterIssuers {
    /// Why the issuers could not be read: `404 NotFound` when cert-manager is not installed, the
    /// refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The issuers, by name.
    pub issuers: Vec<IssuerView>,
    /// The issuer a new domain gets when none is chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// The `ClusterIssuers`, each with its `Ready` condition. Read as the person.
#[utoipa::path(get, path = "/api/v1/cluster/issuers", tag = "cluster",
    operation_id = "getClusterIssuers",
    responses((status = 200, body = ClusterIssuers), Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterIssuers>, ApiError> {
    let cluster = cluster.as_ref();
    let resource = cm::CLUSTER_ISSUERS.resource();
    let read = crate::cluster::modules::read(cluster, &cm::CLUSTER_ISSUERS)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&resource.key())))?;
    let (error, objects, unreadable) = match read {
        Reading::Objects(objects) => (None, objects, Vec::new()),
        Reading::NotInstalled(absent) => (Some(absent), Vec::new(), Vec::new()),
        Reading::Refused(refusal) => (Some(refusal.clone()), Vec::new(), vec![refusal]),
    };
    let mut issuers: Vec<IssuerView> = objects.iter().map(cm::issuer).collect();
    issuers.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(ClusterIssuers {
        error,
        issuers,
        default: state.settings.domains.cluster_issuer.clone(),
        errors: unreadable,
    }))
}
