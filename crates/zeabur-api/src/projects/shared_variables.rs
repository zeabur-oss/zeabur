//! `POST /projects/{p}/shared-variables/plan`: the ConfigMap or Secret of a new group of shared
//! variables, labelled so the project lists it ([`LABEL_SHARED_VARIABLES`]). Nothing is written.

use std::collections::BTreeMap;

use serde::Deserialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::adapters::LABEL_SHARED_VARIABLES;
use zeabur_model::kernel::dns::is_dns_subdomain;
use zeabur_plan::{Change, Draft};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// The kind of object that keeps the values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
pub enum SharedKind {
    /// Anyone who can read the project can read the values.
    ConfigMap,
    /// Only who may read the project's Secrets can read the values.
    Secret,
}

/// A new group of shared variables.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedVariablesForm {
    /// The name of the ConfigMap or Secret.
    pub name: String,
    /// How it keeps the values.
    pub kind: SharedKind,
    /// The variables, by name. At least one.
    pub values: BTreeMap<String, String>,
}

fn refused(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

/// The ConfigMap or Secret of a new group of shared variables, to plan as a new object
/// (`create`). Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/shared-variables/plan", tag = "projects",
    operation_id = "planSharedVariables",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = SharedVariablesForm,
    responses((status = 200, body = Draft), Problems<422>))]
pub(crate) async fn draft(
    _person: Person,
    Path(_project): Path<String>,
    Json(form): Json<SharedVariablesForm>,
) -> Result<Json<Draft>, ApiError> {
    if !is_dns_subdomain(&form.name) {
        return Err(refused(format!(
            "{:?} is not a name: lowercase letters, digits, '-' and '.', up to 253 characters.",
            form.name
        )));
    }
    if form.values.is_empty() {
        return Err(refused("A group needs at least one variable.".to_owned()));
    }
    let metadata = ObjectMeta {
        name: Some(form.name),
        labels: Some(BTreeMap::from([(
            LABEL_SHARED_VARIABLES.to_owned(),
            "true".to_owned(),
        )])),
        ..ObjectMeta::default()
    };
    let object = match form.kind {
        SharedKind::ConfigMap => serde_json::to_value(ConfigMap {
            metadata,
            data: Some(form.values),
            ..ConfigMap::default()
        }),
        SharedKind::Secret => serde_json::to_value(Secret {
            metadata,
            type_: Some("Opaque".to_owned()),
            string_data: Some(form.values),
            ..Secret::default()
        }),
    }
    .map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not write the group as JSON: {e}"),
        ))
    })?;
    Ok(Json(Draft::of(vec![Change::Create {
        object,
        yaml: None,
        generate: BTreeMap::new(),
    }])))
}
