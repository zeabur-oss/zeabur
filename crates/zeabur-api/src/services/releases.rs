//! A service's releases: the pod templates its workload has run, for the Releases tab and
//! rollbacks ([`zeabur_plan::releases`]).

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::WorkloadKind;
use zeabur_plan::Release;

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::snapshot;
use crate::projects::writes::releases::read_history;

/// A workload's releases.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = WorkloadReleaseList)]
pub struct ReleaseList {
    /// Newest first. Jobs and CronJobs have none.
    pub items: Vec<Release>,
    /// The registry and repository of each image in the history, keyed by its original reference.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub repositories: std::collections::BTreeMap<String, String>,
    /// The time from which every release is listed: Kubernetes removes old ones. Absent when none
    /// was removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_since: Option<Timestamp>,
}

/// The releases of a service's workload, newest first, each with its pod template; one is
/// `current`. A rollback is a plan (`rollback` change).
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/releases", tag = "services",
    operation_id = "listServiceReleases",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = ReleaseList), Problems<404>))]
pub(crate) async fn releases(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<ReleaseList>, ApiError> {
    let missing = || {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Project {project} has no {kind} named {name}."),
        ))
    };
    let workload_kind = WorkloadKind::parse(&kind).ok_or_else(missing)?;
    let objects = cluster
        .namespace_workloads(&project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let (snapshot, _) = snapshot(objects, (state.clock)());
    let workload = zeabur_graph::workloads(&snapshot)
        .into_iter()
        .find(|w| w.kind() == workload_kind && w.name() == name)
        .ok_or_else(missing)?;
    if matches!(workload_kind, WorkloadKind::Job | WorkloadKind::CronJob) {
        return Ok(Json(ReleaseList {
            items: Vec::new(),
            repositories: std::collections::BTreeMap::new(),
            known_since: None,
        }));
    }
    let history = read_history(cluster.as_ref(), &project).await?;
    let items = history.of(workload, &snapshot.pods)?;
    Ok(Json(ReleaseList {
        known_since: zeabur_plan::releases::known_since(&items),
        repositories: items
            .iter()
            .flat_map(|r| &r.images)
            .map(|i| (i.clone(), zeabur_graph::builds::repository(i)))
            .collect(),
        items,
    }))
}
