//! Cluster incidents ([`zeabur_gaps::incidents`]): one cause on the cluster's side (a component
//! with no ready replica, a node that is not ready) with the services, domains and projects it
//! reaches.
//!
//! Incidents are their own read, not part of the polled project document: they need cluster-wide
//! lists (Deployments, `DaemonSets`, Nodes, `IngressClasses`) a document should not pay for every
//! few seconds. Each list the person may not read is named in `unreadable`, and the incidents it
//! would have shown are missing; an empty list with nothing unreadable means none was found.
//!
//! A project's incidents are those that reach it. Their services carry the kinds of diagnosis
//! (`symptoms`) the incident explains, so a client shows those diagnoses as the incident's and
//! not as the service's own.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Status};
use zeabur_gaps::{Reach, Wide};
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use zeabur_kube::k8s_openapi::api::core::v1::{Node, Pod};
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::Incident;

use crate::cluster::WIDE_LIMIT;
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::ProjectRead;

/// The incidents found, and the reads that were refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IncidentList {
    /// The incidents, sorted by id.
    pub items: Vec<Incident>,
    /// Reads the person was refused; incidents they would have shown are missing.
    pub errors: Vec<Status>,
}

pub(crate) fn allowed<T>(
    result: Result<T, ClusterError>,
    request: Denied,
    unreadable: &mut Vec<Status>,
) -> Result<T, ApiError>
where
    T: Default,
{
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            let what = request.resource.clone();
            let refusal = error
                .into_unreadable(request)
                .map_err(|other| ApiError::from(other.into_problem(&what)))?;
            unreadable.push(refusal.into());
            Ok(T::default())
        }
    }
}

/// The cluster's components; `None` when their Deployments could not be listed.
pub(crate) async fn components(
    cluster: &dyn Cluster,
    unreadable: &mut Vec<Status>,
) -> Result<Option<Vec<zeabur_gaps::Component>>, ApiError> {
    let (deployments, daemon_sets) = futures_util::join!(
        cluster.list::<Deployment>(None),
        cluster.list::<DaemonSet>(None),
    );
    let refused = deployments.is_err();
    let deployments = allowed(deployments, list_of::<Deployment>(None), unreadable)?;
    let daemon_sets = allowed(daemon_sets, list_of::<DaemonSet>(None), unreadable)?;
    Ok((!refused).then(|| zeabur_gaps::components(&deployments, &daemon_sets)))
}

/// The components and nodes of the cluster, as far as the person may list them.
async fn causes(
    cluster: &dyn Cluster,
    unreadable: &mut Vec<Status>,
) -> Result<
    (
        Vec<zeabur_gaps::Component>,
        Vec<zeabur_gaps::NodeState>,
        Vec<zeabur_gaps::IngressClassFact>,
    ),
    ApiError,
> {
    let (deployments, daemon_sets, nodes) = futures_util::join!(
        cluster.list::<Deployment>(None),
        cluster.list::<DaemonSet>(None),
        cluster.list::<Node>(None),
    );
    let deployments = allowed(deployments, list_of::<Deployment>(None), unreadable)?;
    let daemon_sets = allowed(daemon_sets, list_of::<DaemonSet>(None), unreadable)?;
    let nodes = allowed(nodes, list_of::<Node>(None), unreadable)?;
    let classes = crate::gaps::ingress_class_facts(cluster, unreadable).await?;
    Ok((
        zeabur_gaps::components(&deployments, &daemon_sets),
        zeabur_gaps::node_states(&nodes),
        classes,
    ))
}

/// The incidents that reach the project of `read`, with their refusals added to `unreadable`.
pub(crate) async fn of_project(
    cluster: &dyn Cluster,
    read: &ProjectRead,
    unreadable: &mut Vec<Status>,
) -> Result<Vec<Incident>, ApiError> {
    let (components, nodes, classes) = causes(cluster, unreadable).await?;
    let project = &read.document.project;
    let reach = [Reach {
        project,
        snapshot: &read.snapshot,
    }];
    let mut items = zeabur_gaps::incidents(&components, &nodes, &classes, &reach, &Wide::default());
    items.retain(|incident| incident.projects.contains(&project.namespace));
    Ok(items)
}

/// What on the cluster's side is breaking this project's services: a component down or a node
/// not ready, with the services, domains and projects it reaches.
#[utoipa::path(get, path = "/api/v1/projects/{project}/incidents", tag = "projects",
    operation_id = "listProjectIncidents",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = IncidentList), Problems<403>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<IncidentList>, ApiError> {
    let cluster = cluster.as_ref();
    let read = crate::projects::read(cluster, &project, (state.clock)()).await?;
    let mut unreadable = read.document.errors.clone();
    let items = of_project(cluster, &read, &mut unreadable).await?;
    Ok(Json(IncidentList {
        items,
        errors: unreadable,
    }))
}

/// Every incident on the cluster: a component down or a node not ready, with the domains and
/// projects it reaches, as far as the person can list Ingresses and pods. Services are not named:
/// they are a project's, see `listProjectIncidents`.
#[utoipa::path(get, path = "/api/v1/cluster/incidents", tag = "cluster",
    operation_id = "listClusterIncidents",
    responses((status = 200, body = IncidentList), Problems<401>))]
pub(crate) async fn cluster(Person(cluster): Person) -> Result<Json<IncidentList>, ApiError> {
    let cluster = cluster.as_ref();
    let mut unreadable = Vec::new();
    let (ingresses, pods) = futures_util::join!(
        cluster.list::<Ingress>(None),
        cluster.cluster_pods(WIDE_LIMIT),
    );
    let ingresses = allowed(ingresses, list_of::<Ingress>(None), &mut unreadable)?;
    let pods: Vec<(String, String)> = allowed(pods, list_of::<Pod>(None), &mut unreadable)?
        .pods
        .into_iter()
        .filter_map(|pod| Some((pod.namespace, pod.node_name?)))
        .collect();
    let (components, nodes, classes) = causes(cluster, &mut unreadable).await?;
    let wide = Wide {
        ingresses: &ingresses,
        pods: &pods,
    };
    let items = zeabur_gaps::incidents(&components, &nodes, &classes, &[], &wide);
    Ok(Json(IncidentList {
        items,
        errors: unreadable,
    }))
}
