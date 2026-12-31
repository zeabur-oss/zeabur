//! The cluster suggestion that allows builds in existing projects.

use std::collections::BTreeSet;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_kube::k8s_openapi::api::rbac::v1::ClusterRole;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_model::kernel::builder::{BINDING, BuilderRole, Controller, RoleBinding};

use crate::error::{ApiError, Problems, list_of, read_problem, to_json};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::writes::{self, ClusterWrite, WriteTarget};

/// One RoleBinding creation per project that needs one.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BuildPermissionsPlan {
    /// The writes to review and send back unchanged.
    pub writes: Vec<ClusterWrite>,
}

pub(crate) async fn builder_role(cluster: &dyn Cluster) -> Result<BuilderRole, ClusterError> {
    let roles = cluster.list::<ClusterRole>(None).await?;
    Ok(BuilderRole::discover(roles.iter().map(|r| &r.metadata)))
}

pub(crate) fn missing<'a>(
    controller: &Controller,
    mut projects: BTreeSet<&'a str>,
    bindings: &[RoleBinding],
) -> BTreeSet<&'a str> {
    for binding in bindings {
        if let Some(namespace) = binding.metadata.namespace.as_deref()
            && controller.allowed_by(binding)
        {
            projects.remove(namespace);
        }
    }
    projects
}

fn changed() -> ApiError {
    ApiError::from(Problem::new(
        Kind::Conflict,
        "Build permissions changed. Review the remaining projects and try again.",
    ))
}

async fn planned(
    cluster: &dyn Cluster,
    reviewed: &[ClusterWrite],
) -> Result<BuildPermissionsPlan, ApiError> {
    let role = builder_role(cluster)
        .await
        .map_err(|e| read_problem(e, "ClusterRoles", list_of::<ClusterRole>(None)))?;
    let controller = match role {
        BuilderRole::Known(controller) => controller,
        BuilderRole::Absent if reviewed.is_empty() => {
            return Ok(BuildPermissionsPlan { writes: Vec::new() });
        }
        BuilderRole::Absent | BuilderRole::Unknown => return Err(changed()),
    };
    let namespaces = cluster
        .namespaces()
        .await
        .map_err(|e| read_problem(e, "namespaces", list_of::<Namespace>(None)))?;
    let projects: BTreeSet<_> = namespaces
        .iter()
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|l| l.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name.as_deref())
        .collect();
    writes::in_scope(reviewed, |w| {
        (!projects.contains(w.target.namespace.as_str()))
            .then_some("the namespace is not a project")
    })?;
    let bindings = cluster
        .list::<RoleBinding>(None)
        .await
        .map_err(|e| read_problem(e, "RoleBindings", list_of::<RoleBinding>(None)))?;
    let missing = missing(&controller, projects, &bindings);
    for binding in &bindings {
        if binding.metadata.name.as_deref() == Some(BINDING)
            && let Some(project) = binding.metadata.namespace.as_deref()
            && missing.contains(project)
        {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                format!(
                    "The RoleBinding {BINDING} in {project} already grants different permissions."
                ),
            )));
        }
    }
    let resource = ResourceRef::of::<RoleBinding>();
    let mut writes = Vec::new();
    for project in missing {
        let body = to_json(&controller.binding(project))?;
        let target = WriteTarget::of(&resource, project, BINDING);
        writes.push(ClusterWrite::create(target, body));
    }
    Ok(BuildPermissionsPlan { writes })
}

/// List the projects that need a grant to Zeabur Builder.
#[utoipa::path(post, path = "/api/v1/cluster/build-permissions/plan", tag = "cluster",
    operation_id = "planBuildPermissions",
    responses((status = 200, body = BuildPermissionsPlan), Problems<403>, Problems<409>))]
pub(crate) async fn plan(Person(cluster): Person) -> Result<Json<BuildPermissionsPlan>, ApiError> {
    let mut plan = planned(cluster.as_ref(), &[]).await?;
    writes::review(cluster.as_ref(), &mut plan.writes).await?;
    Ok(Json(plan))
}

/// Create only the reviewed bindings that still match the cluster.
#[utoipa::path(post, path = "/api/v1/cluster/build-permissions/apply", tag = "cluster",
    operation_id = "applyBuildPermissions", request_body = BuildPermissionsPlan,
    responses((status = 204, description = "Created"), Problems<400>, Problems<403>, Problems<409>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(reviewed): Json<BuildPermissionsPlan>,
) -> Result<axum::http::StatusCode, ApiError> {
    let expected = planned(cluster.as_ref(), &reviewed.writes).await?;
    let mut seen = BTreeSet::new();
    for write in &reviewed.writes {
        let namespace = &write.target.namespace;
        let Ok(index) = expected
            .writes
            .binary_search_by(|w| w.target.namespace.cmp(namespace))
        else {
            return Err(changed());
        };
        if !seen.insert(namespace)
            || expected.writes.get(index).is_none_or(|w| {
                w.target != write.target || w.write != write.write || write.fill.is_some()
            })
        {
            return Err(ApiError::from(Problem::new(
                Kind::BadRequest,
                "The write is not a RoleBinding Zeabur plans for this project.",
            )));
        }
    }
    writes::apply(&state, &cluster, reviewed.writes).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
