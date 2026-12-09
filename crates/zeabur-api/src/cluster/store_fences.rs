//! The policy that fences a store from Zeabur Catalog, offered by the cluster suggestion
//! `store-open`.
//!
//! The policy admits only the store's own components and Zeabur (see
//! `zeabur_model::kernel::isolation::store_policy`). A plan returns the policy's creation; apply
//! sends it as the person, so RBAC decides whether they may create NetworkPolicies in the store's
//! namespace.
//!
//! Zeabur on a person's computer has no pod for the policy to admit, so it plans nothing.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::isolation::{STORE_FENCES, StoreFence, store_policy};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::ResourceRef;
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_plan::Write;

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::writes::{self, ClusterWrite, WriteTarget};

/// What fencing a store writes: the policy's creation.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StoreFencePlan {
    /// The write.
    pub writes: Vec<ClusterWrite>,
}

/// The writes a plan returned.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct StoreFenceApply {
    /// The writes.
    pub writes: Vec<ClusterWrite>,
}

/// The fence `name` and its write, for Zeabur in `state`'s namespace.
fn planned(state: &AppState, name: &str) -> Result<(StoreFence, ClusterWrite), ApiError> {
    let fence = STORE_FENCES
        .into_iter()
        .find(|fence| fence.policy == name)
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("Zeabur has no policy {name:?} for a store."),
            ))
        })?;
    let Some(namespace) = state.settings.namespace.as_deref() else {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "Zeabur runs on this computer, so a policy has no Zeabur pod to let in. Fence the \
             store from the Zeabur in the cluster.",
        )));
    };
    let body = serde_json::to_value(store_policy(&fence, namespace))
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    let target = WriteTarget::of(
        &ResourceRef::of::<NetworkPolicy>(),
        fence.namespace,
        fence.policy,
    );
    Ok((fence, ClusterWrite::create(target, body.clone(), &body)))
}

/// Works out the policy that admits to a store only its own components and Zeabur, for a person
/// signed in; writes nothing. `400` where Zeabur runs on a person's computer.
#[utoipa::path(post, path = "/api/v1/cluster/store-fences/{name}/plan", tag = "cluster",
    operation_id = "planStoreFence",
    params(("name" = String, Path, description = "The policy's name")),
    responses((status = 200, body = StoreFencePlan),
              Problems<400>,
              Problems<404>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(_): Person,
    Path(name): Path<String>,
) -> Result<Json<StoreFencePlan>, ApiError> {
    let (_, write) = planned(&state, &name)?;
    Ok(Json(StoreFencePlan {
        writes: vec![write],
    }))
}

/// Creates the policy a plan returned, as you.
#[utoipa::path(post, path = "/api/v1/cluster/store-fences/{name}/apply", tag = "cluster",
    operation_id = "applyStoreFence", request_body = StoreFenceApply,
    params(("name" = String, Path, description = "The policy's name")),
    responses((status = 204, description = "Created"),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(apply): Json<StoreFenceApply>,
) -> Result<axum::http::StatusCode, ApiError> {
    let (fence, expected) = planned(&state, &name)?;
    writes::in_scope(&apply.writes, |write| {
        let target = &write.target;
        if !target.is("networking.k8s.io", "networkpolicies")
            || target.namespace != fence.namespace
            || target.name != fence.policy
        {
            return Some("the write targets another object");
        }
        (!matches!((&write.write, &expected.write),
            (Write::Create { body }, Write::Create { body: wanted }) if body == wanted))
        .then_some("the policy is not the one Zeabur plans")
    })?;
    writes::apply(&state, cluster.as_ref(), apply.writes).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
