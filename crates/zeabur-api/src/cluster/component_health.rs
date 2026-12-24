//! Whether the installed components serve.
//!
//! A component's workloads are the ones its `detection` in Zeabur Catalog names by their labels,
//! whoever installed it. The rule of [`zeabur_gaps::Component::down`] applies to each. A component
//! without such a workload, or with none that wants a replica, is left out: nothing says whether
//! it serves.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::DetectedWorkload;
use zeabur_catalog::format::common::WorkloadKind as DetectedKind;
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::ObjectReference;

use super::catalog;
use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};

/// Whether one installed component serves.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentHealth {
    /// The catalogue component (`traefik`).
    pub component: String,
    /// The workload that wants replicas and has none ready; absent while the component serves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub down: Option<ObjectReference>,
}

/// The health of the installed components.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentHealthList {
    /// Each component whose workloads were found, by id. One that is not here is not known.
    pub items: Vec<ComponentHealth>,
}

/// A workload of the cluster: its labels and its replicas.
struct Workload<'a> {
    kind: DetectedKind,
    kind_name: &'static str,
    meta: &'a ObjectMeta,
    desired: i32,
    ready: i32,
}

impl Workload<'_> {
    fn is(&self, detected: &DetectedWorkload) -> bool {
        self.kind == detected.kind
            && detected.labels.iter().all(|(key, value)| {
                self.meta
                    .labels
                    .as_ref()
                    .is_some_and(|labels| labels.get(key) == Some(value))
            })
    }

    fn reference(&self) -> ObjectReference {
        ObjectReference::complete(
            "apps/v1",
            self.kind_name,
            self.meta.namespace.as_deref(),
            self.meta.name.as_deref().unwrap_or_default(),
        )
    }
}

/// Whether each installed component serves, from its workloads in every namespace, read as the
/// person.
#[utoipa::path(get, path = "/api/v1/cluster/components/health", tag = "cluster",
    operation_id = "listComponentHealth",
    responses((status = 200, body = ComponentHealthList), Problems<403>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ComponentHealthList>, ApiError> {
    let (deployments, stateful_sets, daemon_sets, current) = futures_util::join!(
        cluster.list::<Deployment>(None),
        cluster.list::<StatefulSet>(None),
        cluster.list::<DaemonSet>(None),
        catalog::current(&state),
    );
    let read = |error: zeabur_kube::ClusterError| {
        ApiError::from(error.into_problem("the workloads of the cluster's components"))
    };
    let deployments = deployments.map_err(read)?;
    let stateful_sets = stateful_sets.map_err(read)?;
    let daemon_sets = daemon_sets.map_err(read)?;
    let workloads: Vec<Workload<'_>> = deployments
        .iter()
        .map(|d| Workload {
            kind: DetectedKind::Deployment,
            kind_name: Deployment::KIND,
            meta: &d.metadata,
            desired: d.spec.as_ref().and_then(|s| s.replicas).unwrap_or(1),
            ready: d
                .status
                .as_ref()
                .and_then(|s| s.ready_replicas)
                .unwrap_or(0),
        })
        .chain(stateful_sets.iter().map(|s| {
            Workload {
                kind: DetectedKind::StatefulSet,
                kind_name: StatefulSet::KIND,
                meta: &s.metadata,
                desired: s.spec.as_ref().and_then(|s| s.replicas).unwrap_or(1),
                ready: s
                    .status
                    .as_ref()
                    .and_then(|s| s.ready_replicas)
                    .unwrap_or(0),
            }
        }))
        .chain(daemon_sets.iter().map(|d| Workload {
            kind: DetectedKind::DaemonSet,
            kind_name: DaemonSet::KIND,
            meta: &d.metadata,
            desired: d.status.as_ref().map_or(0, |s| s.desired_number_scheduled),
            ready: d.status.as_ref().map_or(0, |s| s.number_ready),
        }))
        .collect();
    // The parts the problems of the cluster name, such as cert-manager's webhook.
    let parts = zeabur_gaps::components(&deployments, &daemon_sets);
    let items = current
        .components
        .iter()
        .filter_map(|component| {
            let wanted: Vec<&Workload<'_>> = workloads
                .iter()
                .filter(|w| w.desired > 0)
                .filter(|w| component.detection.workloads.iter().any(|d| w.is(d)))
                .collect();
            if wanted.is_empty() {
                return None;
            }
            let part = parts
                .iter()
                .find(|p| p.down() && p.kind.name() == component.id)
                .map(|p| p.workload.clone());
            Some(ComponentHealth {
                component: component.id.clone(),
                down: wanted
                    .iter()
                    .find(|w| w.ready == 0)
                    .map(|w| w.reference())
                    .or(part),
            })
        })
        .collect();
    Ok(Json(ComponentHealthList { items }))
}
