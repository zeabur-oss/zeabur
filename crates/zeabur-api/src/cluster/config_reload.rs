//! Whether Stakater Reloader runs in the cluster (`zeabur_modules::reloader`), for a service's
//! "Restart when its configuration changes" setting and for plans that change a ConfigMap or
//! Secret.
//!
//! Reloader's Deployment is found by listing Deployments' metadata in every namespace, as the
//! person; a person who may not do that gets no `health`, never a `403`: the setting is theirs to
//! use on their own workloads whoever may see Reloader.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_graph::Workload;
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::readiness::{Condition, Readiness};
use zeabur_model::{Health, ObjectReference};
use zeabur_modules::reloader;

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::Person;

/// One Deployment of Reloader.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReloaderDeployment {
    /// The Deployment.
    pub object: ObjectReference,
    /// Its kstatus readiness; none when it could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// Its `status.conditions`, as the controller writes them.
    pub conditions: Vec<Condition>,
}

/// Whether the cluster restarts workloads when their configuration changes.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigReloadView {
    /// `cluster/config-reload`.
    pub id: &'static str,
    /// Whether Reloader runs: `Ok` when a Deployment of it has an available replica, `Fail` when
    /// none has, `Idle` when none is installed. None when Deployments of every namespace could not
    /// be read with the person's rights.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    /// Its Deployments, when found.
    pub deployments: Vec<ReloaderDeployment>,
}

/// What a plan is told from `health`: `Some(true)` when Reloader runs, `None` when that is not
/// known.
pub(crate) const fn runs(health: Option<Health>) -> Option<bool> {
    match health {
        Some(Health::Ok) => Some(true),
        Some(_) => Some(false),
        None => None,
    }
}

/// Reads whether Reloader runs, and its Deployments.
pub(crate) async fn read(cluster: &dyn Cluster) -> (Option<Health>, Vec<ReloaderDeployment>) {
    let resource = reloader::DEPLOYMENTS.resource();
    let metadata = match cluster.list_metadata(&resource, None).await {
        Ok(Some(list)) => list,
        Ok(None) => return (Some(Health::Idle), Vec::new()),
        Err(_) => return (None, Vec::new()),
    };
    let mut parsed = Vec::new();
    let mut found = Vec::new();
    for meta in metadata.iter().filter(|m| reloader::is_reloader(m)) {
        let (Some(namespace), Some(name)) = (meta.namespace.as_deref(), meta.name.as_deref())
        else {
            continue;
        };
        let object = ObjectReference::complete("apps/v1", "Deployment", Some(namespace), name);
        let deployment = match cluster.get_object(&resource, Some(namespace), name).await {
            Ok(Some(object)) => object.try_parse::<Deployment>().ok(),
            Ok(None) => None,
            Err(_) => {
                found.push(ReloaderDeployment {
                    object,
                    readiness: None,
                    conditions: Vec::new(),
                });
                return (None, found);
            }
        };
        found.push(ReloaderDeployment {
            object,
            readiness: deployment
                .as_ref()
                .map(|d| zeabur_graph::readiness(Workload::Deployment(d))),
            conditions: deployment.as_ref().map_or_else(Vec::new, |d| {
                zeabur_graph::conditions(Workload::Deployment(d))
            }),
        });
        parsed.extend(deployment);
    }
    let health = if found.is_empty() {
        Health::Idle
    } else if reloader::running(&parsed) {
        Health::Ok
    } else {
        Health::Fail
    };
    (Some(health), found)
}

/// Whether Stakater Reloader runs in the cluster, so a workload's Reloader annotation takes
/// effect. Always answers: `unknown` when the person may not list Deployments in every
/// namespace.
#[utoipa::path(get, path = "/api/v1/cluster/config-reload", tag = "cluster",
    operation_id = "getConfigReload",
    responses((status = 200, body = ConfigReloadView),
        Problems<401>))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<ConfigReloadView>, ApiError> {
    let (health, deployments) = read(cluster.as_ref()).await;
    Ok(Json(ConfigReloadView {
        id: "cluster/config-reload",
        health,
        deployments,
    }))
}
