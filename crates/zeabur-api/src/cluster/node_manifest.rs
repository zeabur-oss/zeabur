//! One node as YAML. The objects API reads only what is in a project, and a node is in none.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_model::ObjectReference;

use super::maintenance::find_node;
use crate::error::{ApiError, Problems, to_json};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// A node as YAML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeManifest {
    /// The node.
    pub origin: ObjectReference,
    /// The node as YAML, without its status and the server's bookkeeping.
    pub yaml: String,
}

/// One node as YAML, read with the person's own credential.
#[utoipa::path(get, path = "/api/v1/cluster/nodes/{node}/manifest", tag = "cluster",
    operation_id = "getNodeManifest",
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = NodeManifest),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<NodeManifest>, ApiError> {
    let node = to_json(&find_node(cluster.as_ref(), &name).await?)?;
    let yaml = zeabur_graph::manifest::to_yaml(&node)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
    Ok(Json(NodeManifest {
        origin: ObjectReference::complete("v1", "Node", None, &name),
        yaml,
    }))
}
