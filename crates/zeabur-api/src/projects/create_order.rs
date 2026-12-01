//! The order a project's objects written as YAML are created in:
//! `POST /projects/{p}/create-order`.
//!
//! The "Create from YAML" page shows the order while a person writes. The rule is the planner's
//! ([`zeabur_plan::create_order`]), so the page shows what the plan will do. It reads nothing
//! from the cluster.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::Problems;
use crate::extract::Json;
use crate::handlers::Person;

/// What an object says it is.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OrderedObject {
    /// Its `apiVersion`; left out when the object has none yet.
    #[serde(default)]
    pub api_version: Option<String>,
    /// Its `kind`; left out when the object has none yet.
    #[serde(default)]
    pub kind: Option<String>,
}

/// The objects to order.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateOrderRequest {
    /// The objects in written order.
    pub objects: Vec<OrderedObject>,
}

/// The order of creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CreateOrder {
    /// The positions of the objects in `objects`, first created first.
    pub order: Vec<usize>,
}

/// The positions of objects in the order a plan creates them.
#[utoipa::path(post, path = "/api/v1/projects/{project}/create-order", tag = "projects",
    operation_id = "previewCreateOrder",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = CreateOrderRequest,
    responses((status = 200, body = CreateOrder), Problems<400>))]
pub(crate) async fn order(
    Person(_): Person,
    Json(request): Json<CreateOrderRequest>,
) -> Json<CreateOrder> {
    let kinds: Vec<(&str, &str)> = request
        .objects
        .iter()
        .map(|o| {
            (
                o.api_version.as_deref().unwrap_or_default(),
                o.kind.as_deref().unwrap_or_default(),
            )
        })
        .collect();
    Json(CreateOrder {
        order: zeabur_plan::create_order(&kinds),
    })
}
