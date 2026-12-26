//! How a project's services scale automatically.
//!
//! One read of the `ScaledObject`s in the namespace, as the person. A rule is changed with the
//! plan's `create`, `edit` and `delete`.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Status};
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use zeabur_model::{AccessReview, WorkloadKind, WorkloadRef};
use zeabur_modules::Reading;
use zeabur_modules::keda::crd::ScaledObject;
use zeabur_modules::keda::{self, Rule, SCALED_OBJECTS};

use crate::cluster::modules;
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::views::unread;

/// How a project's services scale automatically.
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
    /// Workloads scaled by a `HorizontalPodAutoscaler`.
    pub horizontal: Vec<WorkloadRef>,
    /// The objects that do not read, so their rules are not known.
    pub errors: Vec<Status>,
}

/// KEDA rules and workloads with horizontal autoscaling. `error` says when KEDA is unavailable.
/// `errors` lists unreadable rules and failures to list horizontal autoscalers.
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
    let (read, can_create, horizontal) = tokio::join!(
        modules::read_in(cluster.as_ref(), &SCALED_OBJECTS, Some(&project)),
        cluster.review_access(&create),
        cluster.list::<HorizontalPodAutoscaler>(Some(&project)),
    );
    let mut out = ProjectScaling {
        id: format!("projects/{project}/scaling"),
        error: None,
        can_create: AccessReview::from(can_create),
        items: Vec::new(),
        horizontal: Vec::new(),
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
    match horizontal {
        Ok(rules) => {
            for target in rules
                .into_iter()
                .filter_map(|h| Some(h.spec?.scale_target_ref))
            {
                if target
                    .api_version
                    .as_deref()
                    .is_some_and(|v| !v.starts_with("apps/"))
                {
                    continue;
                }
                if let Some(kind) = [WorkloadKind::Deployment, WorkloadKind::StatefulSet]
                    .into_iter()
                    .find(|kind| kind.as_str() == target.kind)
                {
                    out.horizontal.push(WorkloadRef {
                        kind,
                        name: target.name,
                    });
                }
            }
            out.horizontal.sort();
            out.horizontal.dedup();
        }
        Err(error) => out.errors.push(unread(
            list_of::<HorizontalPodAutoscaler>(Some(&project)),
            error,
        )),
    }
    out.items.sort_by(|a, b| a.workload.cmp(&b.workload));
    Ok(Json(out))
}
