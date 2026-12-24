//! The PersistentVolumeClaims of the whole cluster, by name: which projects and namespaces have
//! disks. How each one is kept and used is read per project (see `crate::projects::storage`).
//!
//! Read as the person, in one list of every namespace. Without that right, the claims are listed
//! namespace by namespace, and each one that cannot be read is named in `errors`. The answer holds
//! at most 5,000 claims and says when it stopped there.

use std::collections::BTreeSet;
use std::sync::Arc;

use futures_util::StreamExt as _;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::isolation::PLATFORM_LABEL;
use zeabur_core::names::is_system_namespace;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::api::core::v1::PersistentVolumeClaim;
use zeabur_kube::{ClaimName, Cluster, ClusterClaims, ClusterExt};
use zeabur_model::ObjectReference;

use super::WIDE_LIMIT;
use crate::error::{ApiError, Problems, list_of, list_read};
use crate::extract::Json;
use crate::handlers::Person;

/// How many namespaces are read at the same time when the cluster-wide list is refused.
const CONCURRENCY: usize = 8;

/// The claims of the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterClaimList {
    /// `cluster/claims`.
    pub id: String,
    /// Each claim, by namespace and name.
    pub items: Vec<ObjectReference>,
    /// Which of their namespaces hold cluster components: Kubernetes' own and the ones Zeabur's
    /// catalogue installs into. Without `list` on namespaces, only Kubernetes' own are known.
    pub components: Vec<String>,
    /// The list stopped at 5,000 claims: there are more.
    pub partial: bool,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// The PersistentVolumeClaims of every namespace you may read them in. Read as you: in one list of
/// all namespaces, else namespace by namespace; what is refused is named in `errors`.
#[utoipa::path(get, path = "/api/v1/cluster/claims", tag = "cluster",
    operation_id = "listClusterClaims",
    responses((status = 200, body = ClusterClaimList), Problems<403>))]
pub(crate) async fn list(Person(cluster): Person) -> Result<Json<ClusterClaimList>, ApiError> {
    let platform = platform_namespaces(cluster.as_ref()).await;
    let mut errors = Vec::new();
    let read = match cluster.cluster_claims(WIDE_LIMIT).await {
        Ok(read) => read,
        Err(error) => {
            let refused = error
                .into_unreadable(list_read("", "persistentvolumeclaims", None))
                .map_err(|e| ApiError::from(e.into_problem("the cluster's claims")))?;
            by_namespace(cluster, refused.into(), &mut errors).await
        }
    };
    let mut claims = read.claims;
    claims.sort();
    let components: BTreeSet<&String> = claims
        .iter()
        .map(|claim| &claim.namespace)
        .filter(|n| is_system_namespace(n) || platform.contains(*n))
        .collect();
    Ok(Json(ClusterClaimList {
        id: "cluster/claims".to_owned(),
        items: claims.iter().map(reference).collect(),
        components: components.into_iter().cloned().collect(),
        partial: read.truncated,
        errors,
    }))
}

/// The namespaces marked as the platform's; none when the person may not list namespaces.
async fn platform_namespaces(cluster: &dyn Cluster) -> BTreeSet<String> {
    let namespaces = cluster.namespaces().await.unwrap_or_default();
    namespaces
        .into_iter()
        .filter(|n| {
            let labels = n.metadata.labels.as_ref();
            labels.is_some_and(|l| l.contains_key(PLATFORM_LABEL))
        })
        .filter_map(|n| n.metadata.name)
        .collect()
}

/// The claims of each namespace the person may list, up to [`WIDE_LIMIT`]. When the namespaces
/// cannot be listed either, both refusals are said.
async fn by_namespace(
    cluster: Arc<dyn Cluster>,
    whole: Status,
    errors: &mut Vec<Status>,
) -> ClusterClaims {
    let mut namespaces: Vec<String> = match cluster.namespaces().await {
        Ok(namespaces) => namespaces
            .into_iter()
            .filter_map(|n| n.metadata.name)
            .collect(),
        Err(error) => {
            errors.push(whole);
            errors.push(crate::views::status_of(error));
            return ClusterClaims::default();
        }
    };
    namespaces.sort();
    let mut reads = futures_util::stream::iter(namespaces)
        .map(|namespace| {
            let cluster = Arc::clone(&cluster);
            async move {
                let read = cluster
                    .list::<PersistentVolumeClaim>(Some(&namespace))
                    .await;
                (namespace, read)
            }
        })
        .buffered(CONCURRENCY);
    let mut found = ClusterClaims::default();
    while let Some((namespace, read)) = reads.next().await {
        match read {
            Ok(claims) => found
                .claims
                .extend(claims.into_iter().map(|claim| ClaimName {
                    namespace: namespace.clone(),
                    name: claim.metadata.name.unwrap_or_default(),
                })),
            Err(error) => errors.push(
                match error.into_unreadable(list_of::<PersistentVolumeClaim>(Some(&namespace))) {
                    Ok(refused) => refused.into(),
                    Err(error) => crate::views::status_of(error),
                },
            ),
        }
        if found.claims.len() > WIDE_LIMIT {
            found.claims.truncate(WIDE_LIMIT);
            found.truncated = true;
            break;
        }
    }
    found
}

fn reference(claim: &ClaimName) -> ObjectReference {
    ObjectReference::complete(
        "v1",
        "PersistentVolumeClaim",
        Some(&claim.namespace),
        &claim.name,
    )
}
