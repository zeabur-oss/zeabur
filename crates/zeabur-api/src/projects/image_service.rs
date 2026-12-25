//! The objects of a new image service: `POST /projects/{p}/image-service/yaml`.
//!
//! The "Docker image" form writes them as YAML for the YAML editor, for a person who wants to
//! change what the form cannot. It reads nothing from the cluster and writes nothing.

use std::collections::BTreeMap;

use axum::extract::State;
use zeabur_plan::{Change, Draft, ImageServiceChange, image_service_objects};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::writes::plan_problem;

/// A draft that creates each object of the service (`create`), in the order a plan creates
/// them. Secret values are in the objects, as the form gave them.
#[utoipa::path(post, path = "/api/v1/projects/{project}/image-service/yaml", tag = "projects",
    operation_id = "previewImageService",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = ImageServiceChange,
    responses((status = 200, body = Draft),
              Problems<400>,
              Problems<422>))]
pub(crate) async fn yaml(
    State(state): State<AppState>,
    Person(_): Person,
    Path(_project): Path<String>,
    Json(change): Json<ImageServiceChange>,
) -> Result<Json<Draft>, ApiError> {
    let issuer = state.settings.domains.cluster_issuer.as_deref();
    let objects = image_service_objects(&change, issuer).map_err(plan_problem)?;
    Ok(Json(Draft::of(
        objects
            .into_iter()
            .map(|object| Change::Create {
                object,
                yaml: None,
                generate: BTreeMap::new(),
                copy_from: None,
            })
            .collect(),
    )))
}
