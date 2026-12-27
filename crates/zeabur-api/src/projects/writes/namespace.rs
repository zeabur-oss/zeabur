//! Project namespace plans and the rights of Zeabur Builder.

use zeabur_core::isolation::PLATFORM_LABEL;
use zeabur_core::problem::Denied;
use zeabur_core::quantity::{bytes, millicores};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::core::v1::Node;
use zeabur_kube::k8s_openapi::api::rbac::v1::ClusterRole;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::kernel::builder::{BuilderRole, RoleBinding};
use zeabur_plan::{
    Change, ChangeReads, ClusterInputs, Input, NodeCapacity, Plan, PlanRequest, Reads,
    ResumedObject, Target,
};

use super::plan_problem;
use crate::cluster::build_permissions::builder_role;
use crate::error::{ApiError, get_read, read_problem};

/// On resume, the namespace that this apply made still counts as new.
pub(super) async fn compute_namespace(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    resume: &[ResumedObject],
    now: &str,
    creating: bool,
) -> Result<Plan, ApiError> {
    let resource = zeabur_kube::ResourceRef::new("", "v1", "namespaces", "Namespace");
    let what = format!("namespace {project}");
    let namespace = match cluster.get_object(&resource, None, project).await {
        Err(e) if creating && e.is_not_found() => Ok(None),
        read => read,
    }
    .map_err(|e| read_problem(e, &what, get_read("", "namespaces", None, project)))?
    .filter(|found| !(creating && made(resume, project, found.metadata.uid.as_deref())))
    .map(serde_json::to_value)
    .transpose()
    .map_err(|e| ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&what)))?;
    let snapshot = zeabur_graph::Snapshot {
        namespace: project.to_owned(),
        ..zeabur_graph::Snapshot::default()
    };
    let platform_namespaces = if creating {
        platform_namespaces(cluster).await
    } else {
        Some(false)
    };
    let (role, bindings, can_allow_builds) = if creating
        || request
            .changes
            .iter()
            .any(|c| matches!(c, Change::Adopt | Change::Unadopt))
    {
        let granting = creating || request.changes.contains(&Change::Adopt);
        build_rights(cluster, project, creating, granting).await
    } else {
        (BuilderRole::Absent, Vec::new(), false)
    };
    let node_capacity = if ChangeReads::of(&request.changes).node_capacity {
        node_capacity(cluster).await
    } else {
        None
    };
    zeabur_plan::plan(
        Input {
            reads: &Reads {
                namespace: namespace.as_ref(),
                ..Reads::default()
            },
            cluster: ClusterInputs {
                platform_namespaces,
                builder_role: &role,
                role_bindings: &bindings,
                can_allow_builds,
                node_capacity: node_capacity.as_ref(),
                ..ClusterInputs::default()
            },
            ..Input::new(&snapshot, now)
        },
        request,
    )
    .map_err(plan_problem)
}

async fn build_rights(
    cluster: &dyn Cluster,
    project: &str,
    creating: bool,
    granting: bool,
) -> (BuilderRole, Vec<RoleBinding>, bool) {
    let role = builder_role(cluster).await.unwrap_or(BuilderRole::Unknown);
    let BuilderRole::Known(controller) = &role else {
        return (role, Vec::new(), false);
    };
    let bindings = if creating {
        Vec::new()
    } else {
        let Ok(found) = cluster.list::<RoleBinding>(Some(project)).await else {
            return (BuilderRole::Unknown, Vec::new(), false);
        };
        found
    };
    if !granting || bindings.iter().any(|b| controller.allowed_by(b)) {
        return (role, bindings, false);
    }
    let create = Denied::new(
        "create",
        RoleBinding::GROUP,
        RoleBinding::URL_PATH_SEGMENT,
        Some(project),
        None,
    );
    let bind = Denied::new(
        "bind",
        ClusterRole::GROUP,
        ClusterRole::URL_PATH_SEGMENT,
        Some(project),
        Some(&controller.role),
    );
    let (create, bind) =
        futures_util::join!(cluster.review_access(&create), cluster.review_access(&bind));
    (
        role,
        bindings,
        matches!((create, bind), (Ok(true), Ok(true))),
    )
}

/// Whether the apply of `resume` made the namespace `project` that has `uid`.
fn made(resume: &[ResumedObject], project: &str, uid: Option<&str>) -> bool {
    uid.is_some()
        && resume.iter().any(|o| {
            o.done
                && !o.deletes
                && o.target == Target::namespace(project)
                && o.uid.as_deref() == uid
        })
}

/// Whether some namespace carries [`PLATFORM_LABEL`]; `None` when the namespaces could not be
/// read.
async fn platform_namespaces(cluster: &dyn Cluster) -> Option<bool> {
    let resource = zeabur_kube::ResourceRef::new("", "v1", "namespaces", "Namespace");
    cluster
        .list_labelled(&resource, None, PLATFORM_LABEL, "true")
        .await
        .ok()
        .map(|found| !found.is_empty())
}

/// The largest allocatable memory and CPU of a node; `None` when the nodes could not be listed
/// or there are none.
pub(crate) async fn node_capacity(cluster: &dyn Cluster) -> Option<NodeCapacity> {
    let nodes = cluster.list::<Node>(None).await.ok()?;
    let allocatable = |key: &str, parse: fn(&str) -> Option<u64>| {
        nodes
            .iter()
            .filter_map(|n| n.status.as_ref()?.allocatable.as_ref()?.get(key))
            .filter_map(|q| parse(&q.0))
            .max()
    };
    Some(NodeCapacity {
        memory_bytes: allocatable("memory", bytes)?,
        cpu_millicores: allocatable("cpu", millicores)?,
    })
}
