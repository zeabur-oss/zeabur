//! What a project's pods use now: one read of metrics-server's `PodMetrics` for the namespace,
//! which the project's Overview and each service page cut per pod.
//!
//! The person needs `list` on `pods.metrics.k8s.io` in the namespace. Kubernetes' aggregated
//! role `system:aggregated-metrics-reader`, which metrics-server installs, adds it to `view`,
//! `edit` and `admin` [ms-rbac], so a person who can see a project's pods can usually see their
//! usage. A pod metrics-server has no sample for is not in the list (see
//! `zeabur_modules::metrics_server`).
//!
//! A memory limit must fit every container [limit range] of the project.
//!
//! [limit range]: https://kubernetes.io/docs/concepts/policy/limit-range/
//!
//! How full its volumes are comes from the metrics store instead (see `crate::cluster::disks`).
//!
//! [ms-rbac]: https://github.com/kubernetes-sigs/metrics-server/blob/master/manifests/base/rbac.yaml

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_core::quantity::{bytes, millicores};
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::api::core::v1::LimitRange;
use zeabur_model::{Health, Listed, ObjectReference};
use zeabur_modules::prometheus_api::PrometheusSample;

use crate::cluster::{disks, modules, node_health};
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// What one container uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContainerUsage {
    /// The container.
    pub name: String,
    /// CPU, in millicores, rounded up.
    pub cpu_millicores: u64,
    /// Memory, the working set, in bytes.
    pub memory_bytes: u64,
}

/// What one pod uses, the sum of its containers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PodUsage {
    /// Its `PodMetrics`.
    pub origin: ObjectReference,
    /// The pod.
    pub pod: String,
    /// CPU, in millicores.
    pub cpu_millicores: u64,
    /// Memory, the working set, in bytes.
    pub memory_bytes: u64,
    /// Its containers.
    pub containers: Vec<ContainerUsage>,
}

/// What a project's pods use now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUsage {
    /// `projects/{project}/usage`.
    pub id: String,
    /// The window CPU is averaged over, as metrics-server writes it (`15s`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// The smallest container memory maximum in bytes, omitted when unknown or unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_memory_limit_bytes: Option<u64>,
    /// Every pod with a sample, by name. A running pod missing here has none yet. Not read: `404`
    /// when metrics-server is not installed, a refusal, else that it did not answer.
    pub pods: Listed<PodUsage>,
}

/// What each pod of a project uses now, from metrics-server: CPU in millicores and memory (the
/// working set) in bytes, per pod and container. Approximate ("meant only for autoscaling
/// purposes"). Always `200`: `pods` says why metrics-server was not read.
#[utoipa::path(get, path = "/api/v1/projects/{project}/usage", tag = "projects",
    operation_id = "getProjectUsage",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectUsage),
              Problems<401>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectUsage>, ApiError> {
    let (ranges, read) = tokio::join!(
        cluster.list::<LimitRange>(Some(&project)),
        modules::read_metrics(
            cluster.as_ref(),
            &zeabur_modules::metrics_server::POD_METRICS,
            Some(&project),
        )
    );
    let max_memory_limit_bytes = ranges
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|range| range.spec)
        .flat_map(|spec| spec.limits)
        .filter(|item| item.type_ == "Container")
        .filter_map(|item| bytes(&item.max?.get("memory")?.0))
        .min();
    let samples = modules::measured(read, |objects| {
        Ok(zeabur_modules::metrics_server::pod_usage(
            &zeabur_modules::try_parsed_all(objects)?,
        ))
    });
    let newest = samples
        .iter()
        .flatten()
        .max_by(|a, b| a.sampled_at.cmp(&b.sampled_at));
    let usage = ProjectUsage {
        id: format!("projects/{project}/usage"),
        max_memory_limit_bytes,
        window: newest.and_then(|pod| pod.window.clone()),
        pods: samples
            .map(|pods| pods.into_iter().map(|pod| view(&project, pod)).collect())
            .into(),
    };
    Ok(Json(usage))
}

fn view(project: &str, pod: zeabur_modules::metrics_server::PodUsage) -> PodUsage {
    let containers: Vec<ContainerUsage> = pod
        .containers
        .into_iter()
        .map(|c| ContainerUsage {
            cpu_millicores: millicores(&c.cpu).unwrap_or(0),
            memory_bytes: bytes(&c.memory).unwrap_or(0),
            name: c.name,
        })
        .collect();
    PodUsage {
        origin: ObjectReference::complete(
            "metrics.k8s.io/v1beta1",
            "PodMetrics",
            Some(project),
            &pod.pod,
        ),
        cpu_millicores: containers
            .iter()
            .fold(0, |sum, c| sum.saturating_add(c.cpu_millicores)),
        memory_bytes: containers
            .iter()
            .fold(0, |sum, c| sum.saturating_add(c.memory_bytes)),
        pod: pod.pod,
        containers,
    }
}

/// How full one claim's volume is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeUsage {
    /// The PersistentVolumeClaim.
    pub claim: String,
    /// Its filesystem's size. It can differ a little from the claim's.
    pub capacity_bytes: u64,
    /// In use.
    pub used_bytes: u64,
    /// Free to use.
    pub available_bytes: u64,
    /// How full it shows: amber from 85% taken, red from 95%.
    pub health: Health,
}

/// How full a project's volumes are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeUsageList {
    /// `projects/{project}/volumes`.
    pub id: String,
    /// Every claim the store has values for, by claim. Not read: `404` when there is no store, a
    /// refusal, else that it did not answer.
    pub volumes: Listed<VolumeUsage>,
    /// The settings ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

/// How full each claim in the kubelets' series is, by namespace and claim.
pub(crate) fn volume_usage(
    samples: &[PrometheusSample],
) -> BTreeMap<(String, String), VolumeUsage> {
    disks::volume_disks(samples)
        .into_iter()
        .map(|(at, disk)| {
            let usage = VolumeUsage {
                claim: at.1.clone(),
                health: node_health::VOLUME.health(node_health::disk_share(Some(&disk))),
                capacity_bytes: disk.capacity_bytes,
                used_bytes: disk.used_bytes,
                available_bytes: disk.available_bytes,
            };
            (at, usage)
        })
        .collect()
}

/// How full each volume of the project is, by claim, from the kubelets' volume metrics in the
/// metrics store, as you. A kubelet measures a volume only while a pod on its node mounts it.
/// Always `200` for a project's name: `volumes` says why the store was not read, such as a
/// missing `get` on its `services/proxy`, and is empty when it holds no values for the project.
/// Reading the store is reading every project's metrics: see the description of `GET
/// /api/v1/settings/metrics-store`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/volumes", tag = "projects",
    operation_id = "getVolumeUsage",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = VolumeUsageList),
              Problems<400>))]
pub(crate) async fn volumes(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<VolumeUsageList>, ApiError> {
    let namespace =
        zeabur_modules::prometheus_api::Namespace::parse(&project).ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                format!("{project:?} is not a project's name."),
            ))
        })?;
    let query = disks::Disks::Volumes(Some(namespace));
    let asked = disks::ask(cluster.as_ref(), &state, query).await;
    let volumes = asked
        .samples
        .map(|samples| volume_usage(&samples).into_values().collect());
    Ok(Json(VolumeUsageList {
        id: format!("projects/{project}/volumes"),
        volumes: volumes.into(),
        errors: asked.errors.into_iter().collect(),
    }))
}
