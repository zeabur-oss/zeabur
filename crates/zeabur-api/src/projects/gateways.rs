//! The Gateway API `Gateway`s a new `HTTPRoute` of a project can attach to: the listeners whose
//! `allowedRoutes` accept an `HTTPRoute` from the project's namespace
//! ([`zeabur_plan::Attachable`]).
//!
//! Gateways are the cluster's, so the person needs `list` on `gateways` in every namespace. A
//! project member usually has not, and then "Add domain" offers only an Ingress.

use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_model::Listed;
use zeabur_model::gateway::Gateway;
use zeabur_plan::Attachable;

use crate::error::{ApiError, Problems, list_read};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::views::unread;

/// A Gateway that accepts an `HTTPRoute` from the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GatewayView {
    /// The Gateway's namespace.
    pub namespace: String,
    /// The Gateway's name.
    pub name: String,
    /// The listeners that accept the route.
    pub listeners: Vec<ListenerView>,
}

/// A listener of a Gateway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListenerView {
    /// The listener's name, a parent's `sectionName`.
    pub name: String,
    /// The hostname it serves; absent when it serves every hostname.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
}

/// The Gateways a project's new `HTTPRoute` can attach to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGateways {
    /// The Gateways, by namespace and name; empty when Gateway API is not installed.
    pub gateways: Listed<GatewayView>,
}

/// The Gateways that accept an `HTTPRoute` from `project`: empty when Gateway API is not installed,
/// or why they were not listed.
pub(crate) async fn attachable<C: Cluster + ?Sized>(
    cluster: &C,
    project: &str,
) -> Result<Vec<Attachable>, ClusterError> {
    let resource = ResourceRef::new("gateway.networking.k8s.io", "v1", "gateways", "Gateway");
    let listed = cluster
        .list_objects(&resource, None)
        .await?
        .unwrap_or_default();
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let gateways: Vec<Gateway> = listed
        .iter()
        .filter_map(|g| serde_json::from_value(serde_json::to_value(g).ok()?).ok())
        .collect();
    // A listener that selects namespaces by label needs the namespace's labels; without them it
    // does not match.
    let namespace = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let labels: BTreeMap<String, String> = cluster
        .get_object(&namespace, None, project)
        .await
        .ok()
        .flatten()
        .and_then(|n| n.metadata.labels)
        .unwrap_or_default();
    Ok(zeabur_plan::attachable(&gateways, project, &labels))
}

/// The Gateways a new `HTTPRoute` of the project can attach to.
#[utoipa::path(get, path = "/api/v1/projects/{project}/gateways", tag = "projects",
    operation_id = "listProjectGateways",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectGateways),
              Problems<403>))]
pub(crate) async fn list(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectGateways>, ApiError> {
    let gateways = attachable(&*cluster, &project)
        .await
        .map(|gateways| gateways.into_iter().map(view).collect())
        .map_err(|error| {
            unread(
                list_read("gateway.networking.k8s.io", "gateways", None),
                error,
            )
        });
    Ok(Json(ProjectGateways {
        gateways: gateways.into(),
    }))
}

fn view(gateway: Attachable) -> GatewayView {
    GatewayView {
        namespace: gateway.namespace,
        name: gateway.name,
        listeners: gateway
            .listeners
            .into_iter()
            .map(|listener| ListenerView {
                name: listener.name,
                hostname: listener.hostname,
            })
            .collect(),
    }
}
