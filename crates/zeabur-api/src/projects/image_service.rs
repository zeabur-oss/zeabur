//! The objects of a new image service: `POST /projects/{p}/image-service/yaml`.
//!
//! The "Docker image" form writes them as YAML for the YAML editor, for a person who wants to
//! change what the form cannot. It reads nothing from the cluster and writes nothing, so the
//! editor opens even when the cluster's admission would refuse the objects as the form made them.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_plan::{ImageServiceChange, image_service_objects};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::writes::plan_problem;

/// The objects of a new image service.
#[derive(Debug, Serialize, ToSchema)]
pub struct ImageServiceObjects {
    /// Each object, in the order a plan creates them. Secret values are in the objects, as the
    /// form gave them.
    #[expect(
        clippy::disallowed_types,
        reason = "the objects are any kind, as the plan makes them"
    )]
    #[schema(value_type = Vec<Object>)]
    pub objects: Vec<serde_json::Value>,
}

/// The objects a `createImageService` change creates, without planning them.
#[utoipa::path(post, path = "/api/v1/projects/{project}/image-service/yaml", tag = "projects",
    operation_id = "previewImageService",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = ImageServiceChange,
    responses((status = 200, body = ImageServiceObjects),
              Problems<400>,
              Problems<422>))]
pub(crate) async fn yaml(
    State(state): State<AppState>,
    Person(_): Person,
    Path(_project): Path<String>,
    Json(change): Json<ImageServiceChange>,
) -> Result<Json<ImageServiceObjects>, ApiError> {
    let issuer = state.settings.domains.cluster_issuer.as_deref();
    let objects = image_service_objects(&change, issuer).map_err(plan_problem)?;
    Ok(Json(ImageServiceObjects { objects }))
}
