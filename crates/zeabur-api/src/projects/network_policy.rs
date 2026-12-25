//! The network-policy module in the API: each project document's reachability extension, and
//! the ready-made policies for one service.
//!
//! The project's `NetworkPolicy` objects are read as the person, in the project's namespace, with
//! the rest of the document; the module evaluates them (see `zeabur_modules::network_policy`). A
//! refused read joins the document's `unreadable`; it never makes the document fail. Whether the
//! cluster's network plugin enforces the policies is not known; clients say it depends on the
//! plugin.

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::{OwnerGraph, Snapshot, workloads};
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_model::http_route::HttpRoute;
use zeabur_model::{Connection, HttpRouteExt, Project, WorkloadKind, id};
use zeabur_modules::Reading;
use zeabur_modules::network_policy::{
    self, ContainerPort, PortRef, Preset, Reachability, ServiceTarget, Workload,
};

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The project's services as reachability sees them: their ids, pod template labels and ports, and
/// the ports of the Kubernetes Services that select their pods. A Job that another object
/// controls, such as a run of a `CronJob`, is left out: it is no service.
pub(crate) fn services(snapshot: &Snapshot) -> Vec<Workload> {
    let is_run = |w: &zeabur_graph::Workload<'_>| {
        w.kind() == WorkloadKind::Job
            && OwnerGraph::references(w.meta())
                .iter()
                .any(|owner| owner.controller == Some(true))
    };
    workloads(snapshot)
        .into_iter()
        .filter(|w| !is_run(w))
        .map(|w| {
            let labels = w
                .pod_template()
                .and_then(|t| t.metadata.as_ref())
                .and_then(|m| m.labels.clone())
                .unwrap_or_default();
            let container_ports = w
                .pod_spec()
                .into_iter()
                .flat_map(|spec| &spec.containers)
                .flat_map(|c| c.ports.iter().flatten())
                .map(|p| ContainerPort {
                    name: p.name.clone(),
                    number: p.container_port,
                    protocol: p.protocol.clone().unwrap_or_else(|| "TCP".to_owned()),
                })
                .collect();
            let service_targets = snapshot
                .services
                .iter()
                .filter_map(|s| s.spec.as_ref())
                .filter(|spec| selects(spec.selector.as_ref(), &labels))
                .flat_map(|spec| spec.ports.iter().flatten())
                .map(|p| ServiceTarget {
                    target: match &p.target_port {
                        Some(IntOrString::String(name)) => PortRef::Name(name.clone()),
                        Some(IntOrString::Int(n)) => PortRef::Number(*n),
                        None => PortRef::Number(p.port),
                    },
                    protocol: p.protocol.clone().unwrap_or_else(|| "TCP".to_owned()),
                })
                .collect();
            Workload {
                id: id::service(&snapshot.namespace, w.kind(), w.name()),
                labels,
                container_ports,
                service_targets,
            }
        })
        .collect()
}

/// A Service with a selector sends traffic to the pods that carry every label of it; one without
/// a selector selects none.
fn selects(selector: Option<&BTreeMap<String, String>>, labels: &BTreeMap<String, String>) -> bool {
    selector.is_some_and(|s| !s.is_empty() && s.iter().all(|(k, v)| labels.get(k) == Some(v)))
}

/// What reachability is computed from, as read for one project.
pub(crate) struct Facts {
    pub(crate) namespace: String,
    pub(crate) policies: Vec<NetworkPolicy>,
    /// The namespaces the person may list; empty when they may not.
    pub(crate) namespaces: Vec<Namespace>,
    pub(crate) workloads: Vec<Workload>,
    pub(crate) connections: Vec<(String, String)>,
}

impl Facts {
    pub(crate) fn input(&self) -> network_policy::Input<'_> {
        network_policy::Input {
            namespace: &self.namespace,
            workloads: &self.workloads,
            policies: &self.policies,
            connections: &self.connections,
            namespaces: &self.namespaces,
        }
    }
}

/// The reachability extension of a project document; `None` when the API is not served. A
/// refused read adds to `unreadable`.
///
/// # Errors
///
/// When kube-apiserver cannot be reached.
pub(crate) async fn extension(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
    connections: &[Connection],
    unreadable: &mut Vec<Status>,
) -> Result<Option<Reachability>, ApiError> {
    Ok(read(cluster, snapshot, connections, unreadable)
        .await?
        .map(|facts| network_policy::reachability(facts.input())))
}

/// The project's NetworkPolicy objects, services and connections; `None` when the API is not
/// served. A refused read adds to `unreadable`.
///
/// # Errors
///
/// When kube-apiserver cannot be reached.
pub(crate) async fn read(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
    connections: &[Connection],
    unreadable: &mut Vec<Status>,
) -> Result<Option<Facts>, ApiError> {
    let reading = crate::cluster::modules::read_in(
        cluster,
        &network_policy::NETWORK_POLICIES,
        Some(&snapshot.namespace),
    )
    .await
    .map_err(|e| ApiError::from(e.into_problem("network policies")))?;
    let objects = match reading {
        Reading::Objects(objects) => objects,
        Reading::NotInstalled(_) => return Ok(None),
        Reading::Refused(refusal) => {
            unreadable.push(refusal);
            return Ok(None);
        }
    };
    // Only a policy selects on their labels. A namespace the person cannot list stays unread, and
    // a selector on its labels stays Limited.
    let namespaces = if objects.is_empty() {
        Vec::new()
    } else {
        cluster.namespaces().await.unwrap_or_default()
    };
    let workloads = services(snapshot);
    let connections: Vec<(String, String)> = connections
        .iter()
        .map(|c| {
            (
                id::service(&snapshot.namespace, c.from.kind, &c.from.name),
                id::service(&snapshot.namespace, c.to.kind, &c.to.name),
            )
        })
        .collect();
    Ok(Some(Facts {
        namespace: snapshot.namespace.clone(),
        namespaces,
        policies: objects
            .into_iter()
            .filter_map(|object| object.try_parse().ok())
            .collect(),
        workloads,
        connections,
    }))
}

/// Services traffic reaches from outside the project: those an Ingress routes to (from the
/// projection) or an HTTPRoute names a Kubernetes Service of in `backendRefs` [gateway-backend],
/// and those behind a `NodePort` or `LoadBalancer` Service. A backend of weight 0 counts: it
/// receives nothing now, but a change to the weight alone opens it to outside traffic, so it is
/// protected as if it did.
///
/// [gateway-backend]: https://gateway-api.sigs.k8s.io/reference/spec/#httpbackendref
pub(crate) fn exposed(project: &Project, http_routes: &[HttpRoute]) -> (Vec<String>, Vec<String>) {
    let backends: Vec<&str> = http_routes
        .iter()
        .flat_map(HttpRouteExt::named_local_services)
        .collect();
    let routed = project
        .services
        .iter()
        .filter(|s| {
            !s.route_names.is_empty()
                || s.endpoint_names
                    .iter()
                    .any(|e| backends.contains(&e.as_str()))
        })
        .map(|s| s.id.clone())
        .collect();
    let published = project
        .services
        .iter()
        .filter(|s| {
            project
                .endpoints_of(s)
                .any(|e| matches!(e.type_.as_deref(), Some("NodePort" | "LoadBalancer")))
        })
        .map(|s| s.id.clone())
        .collect();
    (routed, published)
}

/// The query of [`presets`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct PresetQuery {
    /// The service, `<kind>/<name>` (`deployment/api`; any case).
    service: String,
}

/// The ready-made policies for one service.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresetList {
    /// Isolate first, then allow the ingress controller, then one per other service.
    pub items: Vec<Preset>,
}

/// Ready-made NetworkPolicy objects for one service, to plan as new objects (`create`): isolate
/// it (its project and cluster DNS stay reachable), let the ingress controller (Traefik)
/// reach it, or let one other service reach it. Nothing is written; whether the cluster enforces
/// NetworkPolicy depends on its network plugin.
#[utoipa::path(get, path = "/api/v1/projects/{project}/network-policy/presets", tag = "projects",
    operation_id = "listNetworkPolicyPresets",
    params(("project" = crate::rules::ProjectName, Path), PresetQuery),
    responses((status = 200, body = PresetList), Problems<404>))]
pub(crate) async fn presets(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<PresetList>, ApiError> {
    let wanted = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(name, _)| name == "service")
        .map_or_else(String::new, |(_, value)| value.into_owned());
    let objects = cluster
        .namespace_objects(&project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let (snapshot, _) = crate::projects::snapshot(objects, (state.clock)());
    let (kind, name) = wanted.split_once('/').unwrap_or_default();
    let target = WorkloadKind::parse(kind).map(|k| id::service(&project, k, name));
    let all = services(&snapshot);
    let Some(service) = target.and_then(|t| all.iter().find(|w| w.id == t)) else {
        return Err(ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Project {project} has no service {wanted:?}, or you cannot see it."),
        )));
    };
    Ok(Json(PresetList {
        items: network_policy::presets(&project, service, &all),
    }))
}
