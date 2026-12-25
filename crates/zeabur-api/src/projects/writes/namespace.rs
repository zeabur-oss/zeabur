//! Plans that write the project's Namespace only: creating it, adopting it, letting it go, its
//! details.

use zeabur_core::isolation::PLATFORM_LABEL;
use zeabur_core::quantity::{bytes, millicores};
use zeabur_kube::k8s_openapi::api::core::v1::Node;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_plan::{
    ChangeReads, ClusterInputs, Input, NodeCapacity, Plan, PlanRequest, Reads, ResumedObject,
    Target,
};

use super::plan_problem;
use crate::error::{ApiError, get_read, read_problem};

/// Plans adopting the namespace, letting it go or the project's details: these read and write
/// the Namespace only, so the objects in it are not read (a person may be allowed to label a
/// namespace without reading what is in it). `creating` is a new project's plan, for which the
/// namespace that the apply of `resume` made, told by its `uid`, counts as not there yet.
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
    let platform_namespaces = creating && platform_namespaces(cluster).await;
    let node_capacity = if ChangeReads::of(&request.changes).node_capacity {
        node_capacity(cluster).await
    } else {
        None
    };
    zeabur_plan::plan(
        Input {
            reads: Reads {
                namespace: namespace.as_ref(),
                ..Reads::default()
            },
            cluster: ClusterInputs {
                platform_namespaces,
                node_capacity: node_capacity.as_ref(),
                ..ClusterInputs::default()
            },
            ..Input::new(&snapshot, now)
        },
        request,
    )
    .map_err(plan_problem)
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

/// Whether some namespace carries [`PLATFORM_LABEL`]. A refused or failed read answers `false`:
/// the new project then gets no `NetworkPolicy`, and the cluster's gaps name it later.
pub(crate) async fn platform_namespaces(cluster: &dyn Cluster) -> bool {
    let resource = zeabur_kube::ResourceRef::new("", "v1", "namespaces", "Namespace");
    cluster
        .list_labelled(&resource, None, PLATFORM_LABEL, "true")
        .await
        .is_ok_and(|found| !found.is_empty())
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
