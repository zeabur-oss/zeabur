//! The schema of a kind, for writing its objects as YAML.
//!
//! `GET /schemas/{group}/{version}/{kind}` (`core` for the core group) answers the JSON Schema of
//! one kind at one version, with the schemas it refers to, as kube-apiserver describes the kind to
//! the person ([`zeabur_kube::kind_schema`]). The plan's dry run still decides whether an object
//! is valid.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::kind_schema::{GroupVersionKind, KindSchema};

use super::objects::CORE;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// The JSON Schema of a kind: its `type`, `properties`, `required` and the other keywords at the
/// top, and the schemas it refers to (`#/$defs/<name>`) in `$defs`.
#[derive(Debug, Serialize, ToSchema)]
#[schema(value_type = Object)]
pub struct KindSchemaDocument(KindSchema);

/// The JSON Schema of one kind, as the cluster describes it.
#[utoipa::path(get, path = "/api/v1/schemas/{group}/{version}/{kind}", tag = "resources", operation_id = "getKindSchema",
    params(("group" = String, Path, description = "The API group, `core` for the core group"),
           ("version" = String, Path, description = "The version"),
           ("kind" = String, Path, description = "The kind (`Deployment`)")),
    responses((status = 200, body = KindSchemaDocument), Problems<403>, Problems<404>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path((group, version, kind)): Path<(String, String, String)>,
) -> Result<Json<KindSchemaDocument>, ApiError> {
    let kind = GroupVersionKind {
        group: if group == CORE { String::new() } else { group },
        version,
        kind,
    };
    let schema = cluster
        .kind_schema(&kind)
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's schemas")))?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!(
                    "The cluster does not describe the kind {} at version {}.",
                    kind.kind, kind.version
                ),
            ))
        })?;
    Ok(Json(KindSchemaDocument(schema)))
}
