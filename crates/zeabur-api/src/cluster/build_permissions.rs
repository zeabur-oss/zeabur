//! The cluster suggestion that allows builds in existing projects.

use std::collections::BTreeSet;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_kube::k8s_openapi::api::rbac::v1::ClusterRole;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_model::kernel::builder::{BINDING, BuilderRole, Controller, RoleBinding};

use super::backup_projects::is_project;
use crate::error::{ApiError, Problems, list_of, read_problem};
use crate::extract::Json;
use crate::handlers::Person;
use crate::members::plan::plain;
use crate::writes::{self, ClusterWrite, WriteTarget};

/// One RoleBinding creation per project that needs one.
#[derive(Debug, Clone, Serialize, ToSchema)]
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

/// Builder's controller; `None` when the cluster has no Builder.
async fn controller(cluster: &dyn Cluster) -> Result<Option<Controller>, ApiError> {
    let role = builder_role(cluster)
        .await
        .map_err(|e| read_problem(e, "ClusterRoles", list_of::<ClusterRole>(None)))?;
    match role {
        BuilderRole::Known(controller) => Ok(Some(controller)),
        BuilderRole::Absent => Ok(None),
        BuilderRole::Unknown => Err(changed()),
    }
}

async fn projects(cluster: &dyn Cluster) -> Result<BTreeSet<String>, ApiError> {
    let namespaces = cluster
        .namespaces()
        .await
        .map_err(|e| read_problem(e, "namespaces", list_of::<Namespace>(None)))?;
    Ok(namespaces
        .iter()
        .filter(|n| is_project(n))
        .filter_map(|n| n.metadata.name.clone())
        .collect())
}

/// The write that lets `controller` build in `project`.
fn grant(controller: &Controller, project: &str) -> ClusterWrite {
    let target = WriteTarget::of(&ResourceRef::of::<RoleBinding>(), project, BINDING);
    ClusterWrite::create(target, plain(controller.binding(project)))
}

/// The write that lets the Builder installed now build in each project.
///
/// # Errors
///
/// `409` without a Builder; what the reads refuse.
pub(super) async fn grants(cluster: &dyn Cluster) -> Result<Vec<ClusterWrite>, ApiError> {
    let controller = controller(cluster).await?.ok_or_else(changed)?;
    let projects = projects(cluster).await?;
    Ok(projects.iter().map(|p| grant(&controller, p)).collect())
}

/// List the projects that need a grant to Zeabur Builder.
#[utoipa::path(post, path = "/api/v1/cluster/build-permissions/plan", tag = "cluster",
    operation_id = "planBuildPermissions",
    responses((status = 200, body = BuildPermissionsPlan), Problems<403>, Problems<409>))]
pub(crate) async fn plan(Person(cluster): Person) -> Result<Json<BuildPermissionsPlan>, ApiError> {
    let cluster = cluster.as_ref();
    let Some(controller) = controller(cluster).await? else {
        return Ok(Json(BuildPermissionsPlan { writes: Vec::new() }));
    };
    let projects = projects(cluster).await?;
    let bindings = cluster
        .list::<RoleBinding>(None)
        .await
        .map_err(|e| read_problem(e, "RoleBindings", list_of::<RoleBinding>(None)))?;
    let projects = projects.iter().map(String::as_str).collect();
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
    let mut writes: Vec<_> = missing.iter().map(|p| grant(&controller, p)).collect();
    writes::review(cluster, &mut writes).await?;
    Ok(Json(BuildPermissionsPlan { writes }))
}
