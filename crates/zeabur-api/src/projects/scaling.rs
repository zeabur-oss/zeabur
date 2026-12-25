//! How KEDA scales a project's services (see `zeabur_modules::keda`).
//!
//! One read of the `ScaledObject`s in the namespace, as the person. A rule is changed with the
//! plan's `create`, `edit` and `delete`.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Status};
use zeabur_model::AccessReview;
use zeabur_modules::Reading;
use zeabur_modules::keda::crd::ScaledObject;
use zeabur_modules::keda::{self, Rule, SCALED_OBJECTS};

use crate::cluster::modules;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// How KEDA scales a project's services.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScaling {
    /// `projects/{project}/scaling`.
    pub id: String,
    /// Why the `ScaledObject`s could not be read: `404 NotFound` when the cluster does not serve
    /// them, the refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Whether the person may create a `ScaledObject` in the project.
    pub can_create: AccessReview,
    /// The rules, by workload.
    pub items: Vec<Rule>,
    /// The objects that do not read, so their rules are not known.
    pub errors: Vec<Status>,
}

/// How KEDA scales the services of a project: the range of replicas, the triggers and whether the
/// rule works. Always `200`: `error` says when the cluster does not serve `ScaledObject` or the
/// person may not read it.
#[utoipa::path(get, path = "/api/v1/projects/{project}/scaling", tag = "projects",
    operation_id = "getProjectScaling",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectScaling), Problems<401>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectScaling>, ApiError> {
    let create = Denied::new(
        "create",
        SCALED_OBJECTS.group,
        SCALED_OBJECTS.resource,
        Some(&project),
        None,
    );
    let (read, can_create) = tokio::join!(
        modules::read_in(cluster.as_ref(), &SCALED_OBJECTS, Some(&project)),
        cluster.review_access(&create),
    );
    let mut out = ProjectScaling {
        id: format!("projects/{project}/scaling"),
        error: None,
        can_create: AccessReview::from(can_create),
        items: Vec::new(),
        errors: Vec::new(),
    };
    match read.map_err(|e| ApiError::from(e.into_problem("the ScaledObjects")))? {
        Reading::Objects(objects) => {
            for object in &objects {
                match zeabur_modules::try_parsed::<ScaledObject>(object) {
                    Ok(scaled) => out.items.extend(keda::rule(&scaled)),
                    Err(error) => out.errors.push(error.status()),
                }
            }
        }
        Reading::NotInstalled(error) | Reading::Refused(error) => out.error = Some(error),
    }
    out.items.sort_by(|a, b| a.workload.cmp(&b.workload));
    Ok(Json(out))
}
