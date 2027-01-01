//! Whether the installed components serve.
//!
//! A component's workloads are the ones its `detection` in Zeabur Catalog names by their labels,
//! whoever installed it. The rule of [`zeabur_gaps::Component::down`] applies to each. A component
//! without such a workload, or with none that wants a replica, is left out: nothing says whether
//! it serves.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::DetectedWorkload;
use zeabur_catalog::format::common::WorkloadKind as DetectedKind;
use zeabur_gaps::Component;
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::Resource;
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
struct Workload {
    kind: DetectedKind,
    labels: BTreeMap<String, String>,
    object: ObjectReference,
    desired: i32,
    ready: i32,
}

impl Workload {
    /// Of the `apps/v1` kind `K`, which Zeabur Catalog calls `kind`.
    fn new<K: Resource>(kind: DetectedKind, meta: ObjectMeta, desired: i32, ready: i32) -> Self {
        let name = meta.name.unwrap_or_default();
        Self {
            kind,
            labels: meta.labels.unwrap_or_default(),
            object: ObjectReference::complete(
                K::API_VERSION,
                K::KIND,
                meta.namespace.as_deref(),
                &name,
            ),
            desired,
            ready,
        }
    }

    fn is(&self, detected: &DetectedWorkload) -> bool {
        self.kind == detected.kind
            && (detected.labels.iter()).all(|(key, value)| self.labels.get(key) == Some(value))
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
    let deployment = |d: Deployment| {
        let part = Component::of_deployment(&d);
        let desired = d.spec.and_then(|s| s.replicas).unwrap_or(1);
        let ready = d.status.and_then(|s| s.ready_replicas).unwrap_or(0);
        let kind = DetectedKind::Deployment;
        let workload = Workload::new::<Deployment>(kind, d.metadata, desired, ready);
        (workload, part)
    };
    let stateful_set = |s: StatefulSet| {
        let desired = s.spec.and_then(|s| s.replicas).unwrap_or(1);
        let ready = s.status.and_then(|s| s.ready_replicas).unwrap_or(0);
        let kind = DetectedKind::StatefulSet;
        let workload = Workload::new::<StatefulSet>(kind, s.metadata, desired, ready);
        (workload, None)
    };
    let daemon_set = |d: DaemonSet| {
        let part = Component::of_daemon_set(&d);
        let status = d.status.unwrap_or_default();
        let (desired, ready) = (status.desired_number_scheduled, status.number_ready);
        let kind = DetectedKind::DaemonSet;
        let workload = Workload::new::<DaemonSet>(kind, d.metadata, desired, ready);
        (workload, part)
    };
    let (deployments, stateful_sets, daemon_sets, current) = futures_util::join!(
        cluster.list_all_reduced(deployment),
        cluster.list_all_reduced(stateful_set),
        cluster.list_all_reduced(daemon_set),
        catalog::current(&state),
    );
    let read = |error: zeabur_kube::ClusterError| {
        ApiError::from(error.into_problem("the workloads of the cluster's components"))
    };
    let mut found = deployments.map_err(read)?;
    found.extend(stateful_sets.map_err(read)?);
    found.extend(daemon_sets.map_err(read)?);
    // The parts are what the problems of the cluster name, such as cert-manager's webhook.
    let (workloads, parts): (Vec<Workload>, Vec<Option<Component>>) = found.into_iter().unzip();
    let items = current
        .components
        .iter()
        .filter_map(|component| {
            let wanted: Vec<&Workload> = workloads
                .iter()
                .filter(|w| w.desired > 0)
                .filter(|w| component.detection.workloads.iter().any(|d| w.is(d)))
                .collect();
            if wanted.is_empty() {
                return None;
            }
            let part = parts
                .iter()
                .flatten()
                .find(|p| p.down() && p.kind.name() == component.id)
                .map(|p| p.workload.clone());
            Some(ComponentHealth {
                component: component.id.clone(),
                down: wanted
                    .iter()
                    .find(|w| w.ready == 0)
                    .map(|w| w.object.clone())
                    .or(part),
            })
        })
        .collect();
    Ok(Json(ComponentHealthList { items }))
}
